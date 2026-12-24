#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Vec2};
mod ui_skin;
mod mqtt_ui;
use picorem_studio::{
    appearance, backup, ble_hid,
    catalog::{encode, Catalog},
    catalog_db, command_manager, designer_tools, device, discovery, firmware_update, hybrid_layout, interop,
    layout::{self, Page, Project, Widget, ICON_NAMES, KEYS, TYPES},
    learned, maintenance, mqtt, mqtt_bridge, native_backup, profile_review,
    protocol::{Client, Endpoint, Entry, Info, Power},
    recovery, simulation, sources, studio_tools, wireless,
    workspace::{self, Workspace},
    Result,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};
const IRIS: Color32 = Color32::from_rgb(160, 135, 234);
const SURFACE: Color32 = Color32::from_rgb(33, 36, 44);
const TEXT: Color32 = Color32::from_rgb(238, 236, 248);
const MASKS: &[u8] = include_bytes!("../assets/reference/builtin-icons.bin");
fn main() -> eframe::Result<()> {
    // A standalone, read-only hardware probe for Windows GUI builds which
    // do not have a console. It uses the exact same backend as Inspect.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let handshake = args.first().is_some_and(|a| a == "--usb-handshake-probe");
    if handshake || args.first().is_some_and(|a| a == "--usb-probe") {
        let port = args.get(1).and_then(|a| a.to_str()).unwrap_or("");
        let path = args.get(2).map(PathBuf::from).unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("PicoRem-USB-Probe.txt")
        });
        let (ok, report) = if handshake {
            picorem_studio::protocol::probe_usb_handshake(port)
        } else {
            picorem_studio::protocol::probe_usb(port)
        };
        let result = std::fs::write(&path, &report);
        if let Err(e) = result {
            eprintln!("Cannot write USB probe report {}: {e}", path.display());
            std::process::exit(2);
        }
        std::process::exit(if ok { 0 } else { 1 });
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([1080., 700.])
            .with_title("PicoRem Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "PicoRem Studio",
        options,
        Box::new(|cc| {
            let app = Studio::new();
            install_fonts(&cc.egui_ctx);
            set_theme(&cc.egui_ctx, app.dark);
            Ok(Box::new(app))
        }),
    )
}
fn install_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    {
        let dir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        if let Ok(data) = std::fs::read(dir.join("segoeui.ttf")) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("Segoe UI".into(), egui::FontData::from_owned(data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "Segoe UI".into());
            ctx.set_fonts(fonts);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = ctx;
}
fn set_theme(ctx: &egui::Context, dark: bool) {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = ui_skin::workspace_fill(dark);
    v.window_fill = ui_skin::card_fill(dark);
    v.extreme_bg_color = if dark {
        Color32::from_rgb(18, 21, 28)
    } else {
        Color32::from_rgb(249, 247, 252)
    };
    v.faint_bg_color = if dark {
        Color32::from_rgb(32, 36, 45)
    } else {
        Color32::from_rgb(235, 231, 242)
    };
    let text = if dark {
        Color32::from_rgb(238, 238, 247)
    } else {
        Color32::from_rgb(34, 29, 48)
    };
    let fill = if dark {
        Color32::from_rgb(33, 38, 48)
    } else {
        Color32::from_rgb(237, 233, 245)
    };
    v.override_text_color = Some(text);
    v.widgets.noninteractive.bg_fill = ui_skin::card_fill(dark);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, ui_skin::edge(dark));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, ui_skin::muted(dark));
    for widget in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1_f32, ui_skin::edge(dark));
        widget.fg_stroke = Stroke::new(1_f32, text);
        widget.rounding = egui::Rounding::same(7.);
    }
    v.widgets.hovered.bg_fill = ui_skin::selected_fill(dark);
    v.widgets.hovered.weak_bg_fill = ui_skin::selected_fill(dark);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, ui_skin::accent(dark));
    v.widgets.active.bg_fill = ui_skin::selected_fill(dark);
    v.widgets.active.weak_bg_fill = ui_skin::selected_fill(dark);
    v.widgets.active.bg_stroke = Stroke::new(1_f32, ui_skin::accent(dark));
    v.selection.bg_fill = ui_skin::selected_fill(dark);
    v.selection.stroke = Stroke::new(1_f32, ui_skin::accent(dark));
    v.window_rounding = egui::Rounding::same(10.);
    v.window_stroke = Stroke::new(1_f32, ui_skin::edge(dark));
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8., 7.);
        s.spacing.button_padding = Vec2::new(11., 6.);
        s.spacing.window_margin = egui::Margin::same(16.);
        s.spacing.interact_size = Vec2::new(40., 30.);
        s.text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.));
        s.text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.));
        s.text_styles
            .insert(egui::TextStyle::Heading, FontId::proportional(18.));
        s.text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(12.));
    });
}
fn rgb(c: u16) -> Color32 {
    Color32::from_rgb(
        ((c >> 11) * 255 / 31) as u8,
        (((c >> 5) & 63) * 255 / 63) as u8,
        ((c & 31) * 255 / 31) as u8,
    )
}
fn rgb565(c: Color32) -> u16 {
    ((c.r() as u16 >> 3) << 11) | ((c.g() as u16 >> 2) << 5) | (c.b() as u16 >> 3)
}
fn color(ui: &mut egui::Ui, label: &str, v: &mut u16) {
    ui.horizontal(|ui| {
        let mut c = rgb(*v);
        if ui.color_edit_button_srgba(&mut c).changed() {
            *v = rgb565(c)
        }
        ui.label(label);
    });
}
fn file_open(filter: &str, ext: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter(filter, ext).pick_file()
}
fn file_save(name: &str, ext: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_file_name(name)
        .add_filter(ext, &[ext])
        .save_file()
}
fn bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > limit {
        return Err("File exceeds resource limit".into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}
fn write_new(path: &Path, b: &[u8]) -> Result<()> {
    std::fs::write(path, b).map_err(|e| e.to_string())
}
fn state_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("workspace")
}
enum Worker {
    Inspect(device::Inspection),
    Mutation(String, Result<device::Inspection>),
    Reviewed(device::Directory, Vec<device::Review>, Vec<Vec<u8>>),
    Message(String),
    FirmwareUpdate(Result<firmware_update::Outcome>),
    Pulled(Vec<u8>, String),
    Appearance(appearance::Appearance, Vec<appearance::Wall>),
    Wallpaper(Vec<u8>, String),
    Recovered(recovery::Recovery),
    HidHosts(recovery::Recovery),
    AccessPoints(Vec<wireless::Ap>),
    BridgeReport(String),
    MqttBrokers(Vec<mqtt::BrokerMeta>, String),
    Snapshot(backup::Snapshot, bool),
    LiveTest(String, String),
}
struct GroupDrag {
    original: Vec<(usize, Widget)>,
    origin: Vec2,
}
struct TemplatePreview {
    owner: Option<String>,
    page: usize,
    original: Project,
    next: Project,
    title: String,
    missing: Vec<String>,
}
struct CatalogHybrid {
    model: usize,
    name: String,
    selected: Vec<bool>,
    style: hybrid_layout::Navigation,
    result: Result<hybrid_layout::Plan>,
}
impl CatalogHybrid {
    fn new(index: usize, model: &picorem_studio::catalog::Model, name: &str,
           selected: &[bool], style: hybrid_layout::Navigation) -> Self {
        Self {
            model: index,
            name: name.to_owned(),
            selected: selected.to_vec(),
            style,
            result: hybrid_layout::device(model, name, selected, style),
        }
    }
    fn matches(&self, index: usize, name: &str, selected: &[bool], style: hybrid_layout::Navigation) -> bool {
        self.model == index && self.name == name && self.selected.as_slice() == selected && self.style == style
    }
}
struct HybridPreview {
    owner: Option<String>,
    original: Project,
    origins: Vec<hybrid_layout::Origin>,
    style: hybrid_layout::Navigation,
    fill_missing: bool,
    result: Result<hybrid_layout::Plan>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryScope { All, Infrared, Bluetooth, Mqtt, Local }
impl LibraryScope {
    fn transport(self) -> discovery::Transport {
        match self {
            Self::Infrared => discovery::Transport::Infrared,
            Self::Bluetooth => discovery::Transport::Bluetooth,
            Self::Mqtt => discovery::Transport::Mqtt,
            _ => discovery::Transport::Any,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryTool { Add, Bluetooth, HidMapping, Mqtt, MqttBrokers, Learned, Sources, Staging, Diagnostics, LocalModel }
impl LibraryTool {
    fn title(self) -> &'static str {
        match self {
            Self::Add => "Add device",
            Self::Bluetooth => "Add or recover BLE HID host",
            Self::HidMapping => "Custom HID mappings",
            Self::Mqtt => "MQTT device and command mappings",
            Self::MqttBrokers => "MQTT broker configuration",
            Self::Learned => "Learned IR library",
            Self::Sources => "Catalog settings",
            Self::Staging => "IR staging",
            Self::Diagnostics => "Catalog diagnostics",
            Self::LocalModel => "Manage local model",
        }
    }
}

struct Studio {
    project: Project,
    cat: Catalog,
    staging: interop::Queue,
    staging_error: Option<String>,
    catalog_error: Option<String>,
    restore_error: Option<String>,
    restore_bundle: Option<native_backup::Bundle>,
    restore_domain: native_backup::Domain,
    restore_mode: native_backup::Mode,
    restore_confirm: bool,
    command_manager_open: bool,
    command_index: usize,
    command_name: String,
    command_replace: usize,
    command_confirm: bool,
    learned_id: Option<String>,
    learned_name: String,
    learned_query: String,
    learned_confirm: bool,
    catalog_remove_confirm: bool,
    live_tested: Option<String>,
    page: usize,
    selected: Option<usize>,
    multi: BTreeSet<usize>,
    designer_history: designer_tools::History,
    designer_clipboard: Option<designer_tools::Clipboard>,
    group_drag: Option<GroupDrag>,
    template_preview: Option<TemplatePreview>,
    hybrid_preview: Option<HybridPreview>,
    assign_query: String,
    preview_contact: Option<(usize, Instant, designer_tools::TouchContact)>,
    preview_footer: Option<usize>,
    preview_all: bool,
    tab: usize,
    dark: bool,
    preview: bool,
    path: Option<PathBuf>,
    status: String,
    query: String,
    model: Option<usize>,
    chosen: Vec<bool>,
    catalog_supported: Vec<bool>,
    catalog_nav: hybrid_layout::Navigation,
    catalog_hybrid: Option<CatalogHybrid>,
    name: String,
    ports: Vec<String>,
    port: String,
    wifi: bool,
    ip: String,
    key: String,
    info: Option<Info>,
    entries: Vec<Entry>,
    entry: Option<usize>,
    power: Power,
    confirm: bool,
    worker: Option<mpsc::Receiver<Result<(Option<Info>, Worker)>>>,
    remote: Option<device::Inspection>,
    reviewed: Option<(device::Directory, Vec<device::Review>, Vec<Vec<u8>>)>,
    sync_mode: u8,
    sync_confirm: bool,
    make_active: bool,
    raw_package: Option<Vec<u8>>,
    profile_confirm: bool,
    power_confirm: bool,
    drag: Option<(usize, u8, u8, Vec2)>,
    grid: bool,
    ws: Workspace,
    last_saved: Vec<u8>,
    workspace_read_error: bool,
    port_labels: Vec<(String, String)>,
    activity_create: bool,
    activity_name: String,
    roles: [String; 3],
    remove_confirm: Option<String>,
    migration_errors: Vec<String>,
    key_selected: Option<usize>,
    db_query: String,
    db_brand: String,
    db_related: bool,
    db_family: Option<String>,
    db_search_due: Option<Instant>,
    db_search_generation: u64,
    db_search_worker: Option<
        mpsc::Receiver<(
            u64,
            Result<catalog_db::SearchPage>,
            Option<((Vec<String>, Vec<String>), Vec<catalog_db::SourceStatus>)>,
        )>,
    >,
    db_inventory: Vec<catalog_db::SourceStatus>,
    db_error: Option<String>,

    db_rows: Vec<catalog_db::Row>,
    db_count: usize,
    db_offset: usize,
    db_active: bool,
    library_scope: LibraryScope,
    library_tool: Option<LibraryTool>,
    library_command_group: String,
    library_expand_local: bool,
    db_category: String,
    db_source: String,
    db_collapse: bool,
    db_filters: (Vec<String>, Vec<String>),
    db_alternatives: Vec<catalog_db::Row>,
    observations: Vec<Option<String>>,
    record_details: Option<serde_json::Value>,
    catalog_report: String,
    db_worker: Option<mpsc::Receiver<Result<String>>>,
    db_backup_job: Option<bool>, // true = restore; false = export
    db_restore_path: Option<PathBuf>,
    db_catalog_count: Option<Result<usize>>,
    db_count_worker: Option<mpsc::Receiver<Result<usize>>>,
    db_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    coverage_worker: Option<mpsc::Receiver<Result<String>>>,
    harmony_root: Option<PathBuf>,
    db_load: Option<mpsc::Receiver<Result<picorem_studio::catalog::Model>>>,
    db_load_generation: u64,
    appearance: Option<appearance::Appearance>,
    walls: Vec<appearance::Wall>,
    wall_slot: u8,
    theme: u8,
    boot: bool,
    active_wall: u8,
    wallpaper_path: Option<PathBuf>,
    wallpaper_fit: bool,
    wallpaper_anchor: usize,
    wall_preview: Option<egui::TextureHandle>,
    designer_wall: Option<egui::TextureHandle>,
    show_preview_wall: bool,
    fixed_cpu: bool,
    runtime: String,
    live_confirm: bool,
    live_dialog: bool,
    live_index: usize,
    source_key: String,
    source_approve: bool,
    aps: Vec<wireless::Ap>,
    ssid: String,
    password: String,
    inspection: String,
    connection_error: String,
    recovered: Option<recovery::Recovery>,
    recover_chosen: Vec<bool>,
    recover_copies: bool,
    recover_message: String,
    delete_page_confirm: bool,
    source_context: Option<String>,
    source_command: usize,
    macro_label: String,
    macro_steps: Vec<(u8, u16)>,
    macro_edit: Option<usize>,
    retain_edit: Option<(&'static str, usize)>,
    retain_name: String,
    retain_approved: bool,
    simulator: simulation::Simulator,
    sim_open: bool,
    sim_control: usize,
    sim_hold_ms: u32,
    sim_advance_ms: u32,
    command_query: String,
    pronto_open: bool,
    pronto_name: String,
    pronto_text: String,
    lan_worker: Option<mpsc::Receiver<Result<Vec<String>>>>,
    discovered: Vec<String>,
    update_code: String,
    update_confirm: bool,
    update_file: Option<(String, Vec<u8>)>,
    update_progress: Option<firmware_update::Progress>,
    update_progress_rx: Option<mpsc::Receiver<firmware_update::Progress>>,
    update_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    update_message: String,
    mqtt_ui: mqtt_ui::State,
    hid_hosts: Vec<ble_hid::Host>,
    hid_read_message: String,
    hid_peer: String,
    hid_type: u8,
    hid_brand: String,
    hid_model: String,
    hid_preset: usize,
    hid_selector: u8,
    hid_hex: String,
    hid_label: String,
    route_kind: u8,
    route_name: String,
    route_host: String,
    route_port: u16,
    route_peer: String,
    route_type: u8,
    route_handle: u16,
    route_hex: String,
    route_confirm: bool,
    led_color: u8,
    bridge_report: String,
}
impl Studio {
    fn new() -> Self {
        let dir = state_dir();
        let restore_error = match native_backup::rollback_pending(&dir) {
            Ok(_) => None,
            Err(e) => Some(e),
        };
        let catalog_path = dir.join("catalog.json");
        let (cat, catalog_error) = if catalog_path.exists() {
            match bounded(&catalog_path, 128 * 1024 * 1024)
                .and_then(|b| serde_json::from_slice::<Catalog>(&b).map_err(|e| e.to_string()))
            {
                Ok(c) => (c, None),
                Err(e) => (Catalog::default(), Some(e)),
            }
        } else {
            (Catalog::default(), None)
        };
        let staging_path = dir.join("ir-staging.json");
        let (staging, staging_error) = if staging_path.exists() {
            match bounded(&staging_path, interop::STAGING_CAPACITY as u64)
                .and_then(|b| interop::Queue::decode(&b))
            {
                Ok(q) => (q, None),
                Err(e) => (interop::Queue::default(), Some(e)),
            }
        } else {
            (interop::Queue::default(), None)
        };
        let ws_path = dir.join("studio-workspace.json");
        let (ws, startup) = match Workspace::load(&ws_path) {
            Ok(w) => (w, "Ready".to_owned()),
            Err(e) if ws_path.exists() => (
                Workspace::default(),
                format!("Unable to read workspace: {e}. Original file retained."),
            ),
            Err(_) => (
                Workspace::default(),
                "Ready · add a device to begin.".to_owned(),
            ),
        };
        let project = ws
            .contexts
            .iter()
            .find(|c| Some(&c.id) == ws.selected.as_ref())
            .map(|c| c.project.clone())
            .unwrap_or_default();
        let dark = ws.dark;
        let workspace_read_error = startup.starts_with("Unable to read") || restore_error.is_some();
        let last_saved = serde_json::to_vec(&ws).unwrap_or_default();
        let mut app = Self {
            project,
            cat,
            staging,
            staging_error,
            catalog_error,
            restore_error,
            restore_bundle: None,
            restore_domain: native_backup::Domain::All,
            restore_mode: native_backup::Mode::Merge,
            restore_confirm: false,
            command_manager_open: false,
            command_index: 0,
            command_name: String::new(),
            command_replace: 0,
            command_confirm: false,
            learned_id: None,
            learned_name: String::new(),
            learned_query: String::new(),
            learned_confirm: false,
            catalog_remove_confirm: false,
            live_tested: None,
            page: 0,
            selected: None,
            multi: BTreeSet::new(),
            designer_history: Default::default(),
            designer_clipboard: None,
            group_drag: None,
            template_preview: None,
            hybrid_preview: None,
            assign_query: String::new(),
            preview_contact: None,
            preview_footer: None,
            preview_all: false,
            tab: 0,
            dark,
            preview: false,
            path: None,
            status: startup,
            query: String::new(),
            model: None,
            chosen: vec![],
            catalog_supported: vec![],
            catalog_nav: hybrid_layout::Navigation::Buttons,
            catalog_hybrid: None,
            name: "Living room".into(),
            ports: vec![],
            port: String::new(),
            wifi: false,
            ip: String::new(),
            key: String::new(),
            info: None,
            entries: vec![],
            entry: None,
            power: Power::default(),
            confirm: false,
            worker: None,
            remote: None,
            reviewed: None,
            sync_mode: 0,
            sync_confirm: false,
            make_active: false,
            raw_package: None,
            profile_confirm: false,
            power_confirm: false,
            drag: None,
            grid: true,
            ws,
            last_saved,
            workspace_read_error,
            port_labels: vec![],
            activity_create: false,
            activity_name: "Watch TV".into(),
            roles: Default::default(),
            remove_confirm: None,
            migration_errors: vec![],
            key_selected: None,
            db_query: String::new(),
            db_brand: String::new(),
            db_related: true,
            db_family: None,
            db_search_due: None,
            db_search_generation: 0,
            db_search_worker: None,
            db_inventory: vec![],
            db_error: None,

            db_rows: vec![],
            db_count: usize::MAX,
            db_offset: 0,
            db_active: dir.join("catalog.sqlite3").exists(),
            library_scope: LibraryScope::All,
            library_tool: None,
            library_command_group: String::new(),
            library_expand_local: false,
            db_category: String::new(),
            db_source: String::new(),
            db_collapse: true,
            db_filters: Default::default(),
            db_alternatives: vec![],
            observations: vec![],
            record_details: None,
            catalog_report: String::new(),
            db_worker: None,
            db_backup_job: None,
            db_restore_path: None,
            db_catalog_count: None,
            db_count_worker: None,
            db_cancel: None,
            coverage_worker: None,
            harmony_root: None,
            db_load: None,
            db_load_generation: 0,
            appearance: None,
            walls: vec![],
            wall_slot: 0,
            theme: 0,
            boot: true,
            active_wall: 255,
            wallpaper_path: None,
            wallpaper_fit: false,
            wallpaper_anchor: 0,
            wall_preview: None,
            designer_wall: None,
            show_preview_wall: true,
            fixed_cpu: false,
            runtime: String::new(),
            live_confirm: false,
            live_dialog: false,
            live_index: 0,
            source_key: "irdb".into(),
            source_approve: false,
            aps: vec![],
            ssid: String::new(),
            password: String::new(),
            inspection: String::new(),
            connection_error: String::new(),
            recovered: None,
            recover_chosen: vec![],
            recover_copies: false,
            recover_message: String::new(),
            delete_page_confirm: false,
            source_context: None,
            source_command: 0,
            macro_label: "Action sequence".into(),
            macro_steps: vec![],
            macro_edit: None,
            retain_edit: None,
            retain_name: String::new(),
            retain_approved: false,
            simulator: Default::default(),
            sim_open: false,
            sim_control: 0,
            sim_hold_ms: 800,
            sim_advance_ms: 1000,
            command_query: String::new(),
            pronto_open: false,
            pronto_name: "Learned Pronto".into(),
            pronto_text: String::new(),
            lan_worker: None,
            discovered: vec![],
            update_code: String::new(),
            update_confirm: false,
            update_file: None,
            update_progress: None,
            update_progress_rx: None,
            update_cancel: None,
            update_message: String::new(),
            mqtt_ui: mqtt_ui::State::default(),
            hid_hosts: vec![],
            hid_read_message: String::new(),
            hid_peer: String::new(),
            hid_type: 0,
            hid_brand: "Generic".into(),
            hid_model: "BLE HID host".into(),
            hid_preset: 0,
            hid_selector: 0,
            hid_hex: String::new(),
            hid_label: String::new(),
            route_kind: 0,
            route_name: String::new(),
            route_host: String::new(),
            route_port: 1,
            route_peer: String::new(),
            route_type: 0,
            route_handle: 1,
            route_hex: String::new(),
            route_confirm: false,
            led_color: 0,
            bridge_report: String::new(),
        };
        if !cfg!(test) {
            app.refresh_ports();
        }
        app
    }
    fn report<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.status = format!("Error: {e}");
                None
            }
        }
    }
    fn reset(&mut self, p: Project) {
        self.add_context(p, "Imported profile".into(), 3);
        self.page = 0;
        self.selected = None;
        self.path = None;
        self.confirm = false;
        self.preview = false;
        self.tab = 3;
    }
    fn load(&mut self, b: &[u8]) -> Result<()> {
        let p = if b.starts_with(b"PDP4") {
            Project::decode(b)?
        } else if b.starts_with(b"PDP1") || b.starts_with(b"PDP2") || b.starts_with(b"PDP3") {
            layout::recover_legacy(b)?
        } else {
            let p: Project = serde_json::from_slice(b).map_err(|e| e.to_string())?;
            p.validate_layout()?;
            if !p.base.is_empty() {
                layout::base_info(&p.base)?;
            }
            p
        };
        self.reset(p);
        Ok(())
    }
    fn endpoint(&self) -> Endpoint {
        if self.wifi {
            Endpoint::Wifi {
                ip: self.ip.clone(),
                key: self.key.trim().to_owned(),
            }
        } else {
            Endpoint::Usb(self.port.clone())
        }
    }
    fn run<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Client) -> Result<Worker> + Send + 'static,
    {
        if self.worker.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ep = self.endpoint();
        self.worker = Some(rx);
        self.status = "Communicating with PicoRem…".into();
        self.connection_error.clear();
        self.confirm = false;
        self.sync_confirm = false;
        self.profile_confirm = false;
        self.power_confirm = false;
        self.route_confirm = false;
        std::thread::spawn(move || {
            let result = Client::open(ep).and_then(|mut c| {
                let info = c.info()?;
                f(&mut c).map(|w| (Some(info), w))
            });
            let _ = tx.send(result);
        });
    }
    fn run_update(&mut self, cancel_only: bool) {
        if self.worker.is_some() || !self.wifi || !self.update_confirm {
            return;
        }
        let ip = self.ip.trim().to_owned();
        let code = self.update_code.trim().to_owned();
        if let Err(e) = picorem_studio::protocol::local_ip(&ip) {
            self.update_message = e;
            return;
        }
        if !firmware_update::valid_code(&code) {
            self.update_message = "Enter the eight-digit update code shown on PicoRem.".into();
            return;
        }
        let bytes = if cancel_only {
            Vec::new()
        } else if let Some((_, b)) = &self.update_file {
            b.clone()
        } else {
            return;
        };
        self.update_confirm = false;
        self.reviewed = None;
        self.sync_confirm = false;
        self.confirm = false;
        self.update_progress = None;
        let (tx, rx) = mpsc::channel();
        let (progress_tx, progress_rx) = mpsc::channel();
        self.worker = Some(rx);
        self.update_progress_rx = Some(progress_rx);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.update_cancel = (!cancel_only).then(|| stop.clone());
        self.update_message = if cancel_only { "Cancelling staged firmware…" } else { "Opening firmware update session…" }.into();
        self.status = self.update_message.clone();
        std::thread::spawn(move || {
            let result = if cancel_only {
                firmware_update::cancel_remote(&ip, &code)
            } else {
                firmware_update::upload(&ip, &code, bytes, &stop, |p| {
                    let _ = progress_tx.send(p);
                })
            };
            let _ = tx.send(Ok((None, Worker::FirmwareUpdate(result))));
        });
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.update_progress_rx {
            for p in rx.try_iter() {
                self.status = format!("{}  {} / {} bytes", p.message, p.received, p.total);
                self.update_progress = Some(p);
            }
        }
        if let Some(rx) = &self.lan_worker {
            match rx.try_recv() {
                Ok(result) => {
                    self.lan_worker = None;
                    if let Some(v) = self.report(result) {
                        self.discovered = v;
                        self.status =
                            format!("Found {} PicoRem LAN sessions", self.discovered.len());
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.lan_worker = None;
                    self.status = "LAN discovery stopped".into();
                }
                Err(_) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        }
        if let Some(r) = self.worker.as_ref() {
            match r.try_recv() {
                Ok(result) => {
                    self.worker = None;
                    let result = result.map(|(info, worker)| {
                        if let Some(info) = info {
                            self.info = Some(info);
                        }
                        worker
                    });
                    match result {
                        Ok(Worker::Inspect(snapshot)) => self.accept_inspection(snapshot),
                        Ok(Worker::Mutation(message, inspection)) => {
                            self.reviewed = None;
                            match inspection {
                                Ok(snapshot) => {
                                    self.accept_inspection(snapshot);
                                    self.status = message;
                                }
                                Err(e) => {
                                    self.invalidate_remote();
                                    self.status = format!("{message}. Refresh failed: {e}");
                                    self.connection_error = self.status.clone();
                                }
                            }
                        }
                        Ok(Worker::Reviewed(directory, reviews, images)) => {
                            self.entries = directory.entries.clone();
                            self.entry = None;
                            self.status=format!("Reviewed {} configuration(s); inspect key changes before installing.",reviews.len());
                            self.reviewed = Some((directory, reviews, images));
                        }
                        Ok(Worker::FirmwareUpdate(result)) => {
                            self.update_progress_rx = None;
                            self.update_cancel = None;
                            self.invalidate_remote();
                            self.update_message = match result {
                                Ok(firmware_update::Outcome::Ready) => "Verified on PicoRem. Keep USB power connected and confirm Install on the remote. After restart, inspect again.".into(),
                                Ok(firmware_update::Outcome::Cancelled) => {
                                    self.update_progress = None;
                                    self.update_code.clear();
                                    "Firmware staging cancelled and verified idle. No firmware installed.".into()
                                }
                                Err(e) => format!("Update not confirmed: {e}. Check PicoRem and Wi-Fi. If still armed, retry the same file and code; otherwise re-arm on the remote."),
                            };
                            self.status = self.update_message.clone();
                        }
                        Ok(Worker::Message(m)) => {
                            self.status = m;
                        }
                        Ok(Worker::LiveTest(id, m)) => {
                            self.live_tested = Some(id);
                            self.status = m;
                        }
                        Ok(Worker::Pulled(b, n)) => {
                            let ext = if b.starts_with(b"PDP4") {
                                "pdp4"
                            } else {
                                "pdp"
                            };
                            if let Some(path) = file_save(&format!("{n}.{ext}"), ext) {
                                if self.report(write_new(&path, &b)).is_some() {
                                    self.status = format!("Saved exact verified profile: {n}");
                                }
                            } else {
                                self.status = "Profile read and verified; save canceled".into();
                            }
                        }
                        Ok(Worker::Appearance(a, w)) => {
                            self.theme = a.theme;
                            self.boot = a.boot;
                            self.active_wall = a.slot;
                            self.appearance = Some(a);
                            self.walls = w;
                            self.status = "Appearance read and verified".into();
                        }
                        Ok(Worker::Wallpaper(pixels, name)) => {
                            if let Some(p) = file_save(&format!("{name}.png"), "png") {
                                let r = appearance::as_rgb(&pixels)
                                    .and_then(|i| i.save(p).map_err(|e| e.to_string()));
                                if self.report(r).is_some() {
                                    self.status = "Wallpaper CRC verified and exported".into();
                                }
                            }
                        }
                        Ok(Worker::HidHosts(report)) => {
                            self.hid_hosts = ble_hid::hosts(report.records.iter().filter_map(|r| r.project.as_ref()));
                            let failed = report.records.iter().filter(|r| r.project.is_none()).count();
                            self.hid_read_message = format!("{} host identities from installed profiles · {} unreadable profiles", self.hid_hosts.len(), failed);
                            self.status = self.hid_read_message.clone();
                        }
                        Ok(Worker::Recovered(report)) => {
                            self.hid_hosts = ble_hid::hosts(report.records.iter().filter_map(|r| r.project.as_ref()));
                            self.entries = report.directory.entries.clone();
                            if let Some(snapshot) = &mut self.remote {
                                snapshot.directory = Some(report.directory.clone());
                            }
                            self.entry = None;
                            self.recover_chosen =
                                report.records.iter().map(|r| r.project.is_some()).collect();
                            self.recover_copies = false;
                            let ready = report
                                .records
                                .iter()
                                .filter(|r| r.project.is_some())
                                .count();
                            let exact = report.records.iter().filter(|r| r.raw.is_some()).count();
                            self.recover_message = if report.records.is_empty() {
                                "PicoRem reports no installed profiles.".into()
                            } else {
                                format!("{} installed · {ready} ready to import · {exact} CRC verified. Choose profiles to import locally.", report.directory.entries.len())
                            };
                            self.status = self.recover_message.clone();
                            self.recovered = Some(report);
                            self.tab = 6;
                        }
                        Ok(Worker::MqttBrokers(rows, message)) => {
                            self.mqtt_ui.update_brokers(rows);
                            self.status = message;
                        }
                        Ok(Worker::BridgeReport(report)) => {
                            self.bridge_report = report;
                            self.status = "Bridge operation completed".into();
                        }
                        Ok(Worker::AccessPoints(aps)) => {
                            self.aps = aps;
                            self.status = format!("Found {} Wi-Fi networks", self.aps.len());
                        }
                        Ok(Worker::Snapshot(s, python)) => {
                            if let Some(p) = file_save("PicoRem-device-backup.json", "json") {
                                let r = if python {
                                    backup::encode_python(&s)
                                } else {
                                    serde_json::to_vec(&s).map_err(|e| e.to_string())
                                }
                                .and_then(|b| write_new(&p, &b));
                                if self.report(r).is_some() {
                                    self.status = "Verified device backup saved".into();
                                }
                            }
                        }
                        Err(e) => {
                            self.status = format!("Error: {e}");
                            self.invalidate_remote();
                            self.connection_error = e;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker = None;
                    if self.update_progress_rx.take().is_some() {
                        self.update_cancel = None;
                        self.update_message = "Update worker stopped; verify state on PicoRem before retrying.".into();
                    }
                    self.invalidate_remote();
                    self.status = "Device worker stopped unexpectedly".into();
                    self.connection_error = self.status.clone();
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
            }
        }
    }
    fn save_catalog(&self) -> Result<()> {
        if self.restore_error.is_some() || self.catalog_error.is_some() {
            return Err("Local catalog or restore journal is unreadable; preserve the original and use complete native restore or repair it before saving.".into());
        }
        use std::io::Write;
        let dir = state_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(&self.cat).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
        file.write_all(&bytes)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        file.persist(dir.join("catalog.json"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn commit_staging(&mut self, next: interop::Queue) -> Result<()> {
        if self.staging_error.is_some() || self.restore_error.is_some() {
            return Err("Existing staging file could not be read; back it up and repair it before changing the queue.".into());
        }
        next.save(&state_dir().join("ir-staging.json"))?;
        self.staging = next;
        Ok(())
    }
    fn stage_ui(&mut self, ui: &mut egui::Ui) {
        let label = format!(
            "IR staging · {} models / {} commands",
            self.staging.models.len(),
            self.staging.command_count()
        );
        egui::CollapsingHeader::new(label).default_open(true).show(ui, |ui| {
            ui.label("PC-only staging for Python Studio. These JSON records are not firmware packages; no remote changes are made.");
            if let Some(e) = &self.staging_error {
                ui.colored_label(Color32::LIGHT_RED, format!("Staging file invalid: {e}. Original retained at {}. Repair or move it, then restart Studio.",state_dir().join("ir-staging.json").display()));
                return;
            }
            let bytes=self.staging.encode().map(|b|b.len()).unwrap_or(0);
            ui.label(format!("{bytes} / {} bytes (legacy provisional IRDB allowance)",interop::STAGING_CAPACITY));
            ui.add(egui::ProgressBar::new(bytes as f32 / interop::STAGING_CAPACITY as f32));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Merge staging file…").clicked() {
                    if let Some(p)=file_open("Python IR staging", &["json"]) {
                        let r=bounded(&p,interop::STAGING_CAPACITY as u64)
                            .and_then(|b|interop::Queue::decode(&b))
                            .and_then(|q|self.staging.merge(&q))
                            .and_then(|q|self.commit_staging(q));
                        if self.report(r).is_some() {self.status="IR staging merged; existing identities retained.".into();}
                    }
                }
                if ui.button("Export staging JSON…").clicked() {
                    if let Some(p)=file_save("PicoRem-ir-staging.json","json") {
                        let r=self.staging.encode().and_then(|b|write_new(&p,&b));
                        if self.report(r).is_some() {self.status="Python-compatible PC staging exported.".into();}
                    }
                }
                if ui.button("Export staged IR backup…").clicked() {
                    if let Some(p)=file_save("PicoRem-ir-backup.json","json") {
                        let r=self.staging.ir_backup().and_then(|b|write_new(&p,&b));
                        if self.report(r).is_some() {self.status="Python IR backup exported (staged models only; no learned records).".into();}
                    }
                }
                if ui.add_enabled(!self.staging.models.is_empty(),egui::Button::new("Add staged models to local library")).clicked() {
                    let r=self.cat.add_models(self.staging.catalog_models()).and_then(|n|self.save_catalog().map(|_|n));
                    if let Some(n)=self.report(r) {self.status=format!("Added {n} models to local library; staging retained. Index imported models to include them in indexed search.");}
                }
            });
            let mut remove=None;
            egui::ScrollArea::vertical().id_salt("staged-models").max_height(160.).show(ui,|ui| {
                for (id,m) in &self.staging.models {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{} {} · {} commands · {}",m["brand"].as_str().unwrap_or(""),m["model"].as_str().unwrap_or(""),m["commands"].as_array().map_or(0,Vec::len),m["source"].as_str().unwrap_or("")));
                        if ui.button("Remove from staging").on_hover_text("Does not remove library records or remote profiles").clicked() {remove=Some(id.clone());}
                    });
                }
            });
            if let Some(id)=remove {
                let mut next=self.staging.clone(); next.models.remove(&id);
                let r=self.commit_staging(next); if self.report(r).is_some(){self.status="Removed from PC staging only.".into();}
            }
        });
    }
    fn migrate_bundle(&mut self, w: Workspace, errors: Vec<String>) -> Result<usize> {
        if self.workspace_read_error {
            return Err(
                "Repair or back up the unreadable native workspace before importing.".into(),
            );
        }
        let models = interop::legacy_models(w.legacy_ir.as_ref().ok_or("Missing IR domain")?)?;
        if !models.is_empty() {
            self.cat.add_models(models)?;
            self.save_catalog()?;
        }
        self.migration_errors = errors;
        Ok(self.merge_workspace(w))
    }
    fn import_catalog(&mut self) {
        if let Some(p) = file_open(
            "Import IR catalog",
            &[
                "json", "zip", "ir", "csv", "rmdu", "girr", "xml", "irplus", "conf", "lirc",
                "lircd", "pronto", "hex", "txt", "gc", "ircode",
            ],
        ) {
            let r = self.cat.import(&p);
            if let Some(n) = self.report(r) {
                let result = self.save_catalog();
                if self.report(result).is_some() {
                    self.set_library_scope(LibraryScope::Local);
                    self.library_tool = None;
                    self.query.clear();
                    self.db_brand.clear();
                    self.db_category.clear();
                    self.db_source.clear();
                    if n > 0 {
                        self.select_model(self.cat.models.len() - 1);
                    }
                    self.status = format!("Imported {n} new models; existing records retained");
                }
            }
        }
    }
    fn stash(&mut self) {
        if let Some(c) = self
            .ws
            .contexts
            .iter_mut()
            .find(|c| Some(&c.id) == self.ws.selected.as_ref())
        {
            c.project = self.project.clone();
        }
        self.ws.dark = self.dark;
    }
    fn persist(&mut self) {
        self.stash();
        let snapshot = serde_json::to_vec(&self.ws).unwrap_or_default();
        if self.workspace_read_error || self.restore_error.is_some() {
            return;
        }
        if snapshot != self.last_saved {
            match self.ws.save(&state_dir().join("studio-workspace.json")) {
                Ok(()) => self.last_saved = snapshot,
                Err(e) => self.status = format!("Workspace not saved: {e}"),
            }
        }
    }
    fn select_context(&mut self, id: String) {
        self.stash();
        if let Some(c) = self.ws.contexts.iter().find(|c| c.id == id) {
            self.project = c.project.clone();
            self.ws.selected = Some(id);
            self.page = 0;
            self.clear_designer_selection();
            self.designer_history = Default::default();
            self.template_preview = None;
            self.hybrid_preview = None;
            self.preview = false;
            self.confirm = false;
            self.path = None;
            self.macro_edit = None;
            self.macro_steps.clear();
            self.retain_edit = None;
            self.retain_approved = false;
            self.sim_control = 0;
            self.key_selected = None;
            self.drag = None;
            self.command_index = 0;
            self.command_name.clear();
            self.command_replace = 0;
            self.command_confirm = false;
        }
    }
    fn add_context(&mut self, p: Project, description: String, tab: usize) {
        self.stash();
        let c = workspace::Context::new(p, description);
        let id = c.id.clone();
        self.ws.contexts.push(c);
        self.select_context(id);
        self.tab = tab;
    }
    fn refresh_ports(&mut self) {
        #[cfg(target_os = "linux")]
        if !Path::new("/sys/class/tty").exists() {
            self.status = "Serial enumeration unavailable on this system".into();
            return;
        }
        match serialport::available_ports() {
            Ok(mut ports) => {
                ports.sort_by_key(|p|(!matches!(&p.port_type,serialport::SerialPortType::UsbPort(u) if u.vid==0xcafe && u.pid==0x4001),p.port_name.clone()));
                self.port_labels = ports
                    .iter()
                    .map(|p| {
                        let description = match &p.port_type {
                            serialport::SerialPortType::UsbPort(u) => u
                                .product
                                .clone()
                                .unwrap_or_else(|| format!("USB {:04X}:{:04X}", u.vid, u.pid)),
                            _ => "Serial port".into(),
                        };
                        (
                            p.port_name.clone(),
                            format!("{} · {}", p.port_name, description),
                        )
                    })
                    .collect();
                self.ports = ports.into_iter().map(|p| p.port_name).collect();
                if !self.ports.contains(&self.port) {
                    self.port = self.ports.first().cloned().unwrap_or_default();
                }
            }
            Err(e) => self.status = format!("USB enumeration: {e}"),
        }
    }
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui|{
            ui_skin::glyph(ui,"brand",30.,ui_skin::accent(self.dark));
            ui.vertical(|ui|{
                ui.spacing_mut().item_spacing.y=0.;
                ui.label(RichText::new("PicoRem Studio").strong().size(19.));
                ui.label(RichText::new("Local workspace").size(11.).color(ui_skin::muted(self.dark)));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                if ui.add(ui_skin::primary(ui,"sync","Review & Sync")).clicked(){self.tab=10;self.confirm=false;}
                if ui.add(ui_skin::button(ui,"remote","My PicoRem")).clicked(){self.tab=6;}
                let connected=self.info.is_some();
                ui.allocate_ui_with_layout(Vec2::new(180.,40.),egui::Layout::left_to_right(egui::Align::Center),|ui|{
                    ui_skin::glyph(ui,if self.wifi{"wifi"}else{"usb"},21.,if connected{ui_skin::good(self.dark)}else{ui_skin::muted(self.dark)});
                    ui.vertical(|ui|{
                        ui.spacing_mut().item_spacing.y=0.;
                        ui.label(RichText::new(if connected{"PicoRem inspected"}else{"Not connected"}).strong().size(13.));
                        let battery=self.remote.as_ref().and_then(|r|r.battery.as_ref()).and_then(|b|b.percent);
                        let sub=if connected{
                            format!("{}{}",if self.wifi{"Wi-Fi"}else{"USB"},battery.map(|n|format!(" · {n}% battery")).unwrap_or_default())
                        }else{"Offline workspace".into()};
                        ui.label(RichText::new(sub).size(11.).color(ui_skin::muted(self.dark))).on_hover_text("Status from last successful inspection. Review & Sync performs its own verification.");
                    });
                });
            });
        });
    }
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.add_space(12.);
        for (group, items) in [
            (
                "WORKSPACE",
                &[
                    (0, "home", "Home"),
                    (1, "tv", "Devices"),
                    (2, "activities", "Activities"),
                    (3, "remote", "Remote Designer"),
                    (4, "search", "Device Library"),
                    (5, "palette", "Appearance"),
                ][..],
            ),
            (
                "REMOTE",
                &[
                    (6, "usb", "My PicoRem"),
                    (7, "folder", "Backup & Recovery"),
                    (8, "settings", "Settings"),
                ][..],
            ),
        ] {
            ui.label(
                RichText::new(group)
                    .size(11.)
                    .color(ui_skin::muted(self.dark))
                    .strong(),
            );
            ui.add_space(4.);
            for &(id, icon, label) in items {
                if ui_skin::nav(ui, icon, label, self.tab == id).clicked() {
                    self.tab = id;
                }
            }
            ui.add_space(18.);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(
                RichText::new(concat!("Offline-first · r", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(ui_skin::muted(self.dark)),
            );
            ui.add_space(6.);
            if ui_skin::nav(ui, "sliders", "Advanced Tools", self.tab == 9).clicked() {
                self.tab = 9;
            }
        });
    }
    fn home_setup(&mut self, ui: &mut egui::Ui) {
        let devices = self.ws.contexts.iter().filter(|c| !c.activity()).count();
        let configured = self
            .ws
            .contexts
            .iter()
            .filter(|c| c.project.compile().is_ok())
            .count();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ui_skin::button(
                    ui,
                    "search",
                    if devices == 0 {
                        "Find your equipment"
                    } else {
                        "Add another device"
                    },
                ))
                .clicked()
            {
                self.open_device_library();
            }
            if ui
                .add_enabled(devices > 0, ui_skin::button(ui, "edit", "Review controls"))
                .clicked()
            {
                if self.ws.selected.is_none() {
                    if let Some(id) = self
                        .ws
                        .contexts
                        .iter()
                        .find(|c| !c.activity())
                        .map(|c| c.id.clone())
                    {
                        self.select_context(id);
                    }
                }
                self.tab = 3;
            }
            if ui
                .add_enabled(
                    devices > 0,
                    ui_skin::button(ui, "activities", "Create activity"),
                )
                .clicked()
            {
                self.tab = 2;
            }
            if ui
                .add_enabled(configured > 0, ui_skin::button(ui, "sync", "Review & Sync"))
                .clicked()
            {
                self.tab = 10;
            }
        });
        if devices == 0 {
            ui.label("Start in Device Library: import or index IR codes, search by brand and model, test a code set, then create its suggested layout. Recover from PicoRem if it already has profiles.");
        } else {
            ui.label(format!(
                "{configured} of {} profiles compile successfully.",
                self.ws.contexts.len()
            ));
        }
        if ui
            .add(ui_skin::button(
                ui,
                "download",
                "Recover profiles from PicoRem",
            ))
            .clicked()
        {
            self.open_recovery();
        }
    }
    fn framed_profile_preview(&mut self, ui: &mut egui::Ui, max_scale: f32) {
        if self.ws.selected.is_none() || self.project.pages.is_empty() {
            ui.vertical_centered(|ui| {
                ui_skin::icon_tile(ui, "remote", 56.);
                ui.label("Select or add a device to preview its layout.");
            });
            return;
        }
        self.load_designer_wall(ui.ctx());
        let scale = ((ui.available_width() - 30.) / 240.).clamp(0.45, max_scale);
        ui.vertical_centered(|ui| {
            let (outer, _) = ui.allocate_exact_size(
                Vec2::new(240. * scale + 16., 320. * scale + 16.),
                Sense::hover(),
            );
            ui.painter()
                .rect_filled(outer, 12., Color32::from_rgb(10, 13, 19));
            ui.painter()
                .rect_stroke(outer, 12., Stroke::new(1_f32, ui_skin::edge(self.dark)));
            let r = outer.shrink(8.);
            let (old_preview, old_page) = (self.preview, self.page);
            self.preview = true;
            self.page = (self.project.initial as usize).min(self.project.pages.len() - 1);
            self.draw_screen(&ui.painter_at(r), r, scale);
            self.preview = old_preview;
            self.page = old_page;
            ui.label(
                RichText::new("Current Studio layout · 240 × 320")
                    .small()
                    .color(ui_skin::muted(self.dark)),
            );
        });
    }
    fn home(&mut self, ui: &mut egui::Ui) {
        self.stash();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Your home setup").size(29.).strong());
                ui.label(
                    RichText::new("Configure once. Take your remote anywhere.")
                        .color(ui_skin::muted(self.dark)),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(ui_skin::primary(ui, "plus", "Add a device"))
                    .clicked()
                {
                    self.open_device_library();
                }
            });
        });
        ui.add_space(13.);
        let directory_known = self
            .remote
            .as_ref()
            .and_then(|r| r.directory.as_ref())
            .is_some()
            || self.reviewed.is_some();
        let directory = directory_known.then_some(self.entries.as_slice());
        let rows: Vec<_> = self
            .ws
            .contexts
            .iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.project.name.clone(),
                    c.description.clone(),
                    c.activity(),
                    ui_skin::profile_state(&c.project, directory),
                )
            })
            .collect();
        let devices = self.entries.iter().filter(|e| e.kind == 0).count();
        let activities = self.entries.iter().filter(|e| e.kind == 1).count();
        let needs_review = rows
            .iter()
            .filter(|r| {
                matches!(
                    r.4,
                    ui_skin::ProfileState::Draft
                        | ui_skin::ProfileState::Changed
                        | ui_skin::ProfileState::New
                )
            })
            .count();
        let selected = rows
            .iter()
            .find(|r| Some(&r.0) == self.ws.selected.as_ref())
            .cloned();
        panel(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let width = ui.available_width();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(width * 0.33, 103.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::Frame::none()
                            .fill(ui_skin::selected_fill(self.dark))
                            .rounding(9.)
                            .inner_margin(12.)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let (icon, title, desc) = selected
                                    .as_ref()
                                    .map(|(_, n, d, a, _)| {
                                        (ui_skin::context_icon(n, d, *a), n.as_str(), d.as_str())
                                    })
                                    .unwrap_or((
                                        "remote",
                                        "Your first device",
                                        "Choose equipment from the library",
                                    ));
                                ui.horizontal(|ui| {
                                    ui_skin::glyph(ui, icon, 34., ui_skin::accent(self.dark));
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(title).size(20.).strong(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(title);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(desc)
                                                    .small()
                                                    .color(ui_skin::muted(self.dark)),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(desc);
                                    });
                                });
                                if ui
                                    .add(ui_skin::button(
                                        ui,
                                        if selected.is_some() { "edit" } else { "search" },
                                        if selected.is_some() {
                                            "Open Remote Designer"
                                        } else {
                                            "Find your equipment"
                                        },
                                    ))
                                    .clicked()
                                {
                                    if selected.is_some() {
                                        self.tab = 3;
                                    } else {
                                        self.open_device_library();
                                    }
                                }
                            });
                    },
                );
                ui.vertical(|ui| {
                    ui.label(RichText::new("On your remote").size(16.).strong());
                    let ink = ui.visuals().text_color();
                    ui.columns(3, |cols| {
                        for (col, (label, n, tint)) in cols.iter_mut().zip([
                            ("Devices", devices, ink),
                            ("Activities", activities, ink),
                            ("Need review", needs_review, ui_skin::warning(self.dark)),
                        ]) {
                            col.label(
                                RichText::new(if directory_known {
                                    n.to_string()
                                } else {
                                    "—".into()
                                })
                                .size(26.)
                                .strong()
                                .color(tint),
                            );
                            col.label(
                                RichText::new(label)
                                    .size(12.)
                                    .color(ui_skin::muted(self.dark)),
                            );
                        }
                    });
                    ui.label(
                        RichText::new(if directory_known {
                            "Last inspected directory · review before syncing"
                        } else {
                            "Inspect PicoRem to show installed profiles"
                        })
                        .small()
                        .color(ui_skin::muted(self.dark)),
                    );
                });
            });
        });
        ui.add_space(12.);
        let width = ui.available_width();
        ui.horizontal_top(|ui|{
            let left=(width*0.62).min(width-260.);
            ui.allocate_ui_with_layout(Vec2::new(left,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
                for (is_activity,title,icon,action) in [(false,"Devices","tv","Manage devices"),(true,"Activities","activities","Create activity")]{
                    panel(ui,|ui|{
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui|{
                            ui_skin::section(ui,icon,title);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                if ui.add(ui_skin::button(ui,if is_activity{"plus"}else{"right"},action)).clicked(){
                                    if is_activity{self.activity_create=true;self.tab=2;}else{self.tab=1;}
                                }
                            });
                        });
                        if !rows.iter().any(|r|r.3==is_activity){
                            ui.label(RichText::new(if is_activity{"No activities configured."}else{"No devices configured."}).color(ui_skin::muted(self.dark)));
                        }
                        for (id,name,desc,is_a,state) in rows.iter().filter(|r|r.3==is_activity){
                            ui_skin::divider(ui);
                            ui.horizontal(|ui|{
                                ui_skin::icon_tile(ui,ui_skin::context_icon(name,desc,*is_a),40.);
                                let title_width=(ui.available_width()-126.).max(90.);
                                ui.allocate_ui_with_layout(Vec2::new(title_width,40.),egui::Layout::top_down(egui::Align::Min),|ui|{
                                    if ui.add(egui::Button::new(RichText::new(name).strong()).truncate().frame(false).selected(self.ws.selected.as_ref()==Some(id))).on_hover_text(format!("Open profile: {name}")).clicked(){
                                        self.select_context(id.clone());self.tab=if *is_a{2}else{3};
                                    }
                                    if !desc.is_empty(){ui.add(egui::Label::new(RichText::new(desc).small().color(ui_skin::muted(self.dark))).truncate());}
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                    ui.label(RichText::new(state.label()).small().strong().color(state.tint(self.dark))).on_hover_text("Compared with the last verified directory, not a live read.");
                                });
                            });
                        }
                    });
                    ui.add_space(10.);
                }
                panel(ui,|ui|{
                    egui::CollapsingHeader::new("Setup and recovery").default_open(rows.is_empty()).show(ui,|ui|self.home_setup(ui));
                });
            });
            ui.allocate_ui_with_layout(Vec2::new((width-left-8.).max(230.),0.),egui::Layout::top_down(egui::Align::Min),|ui|{
                panel(ui,|ui|{
                    ui.set_min_width(ui.available_width());
                    ui_skin::section(ui,"remote","Remote preview");ui.add_space(7.);
                    self.framed_profile_preview(ui,1.12);
                    ui.add_space(12.);
                    if ui.add_enabled(self.ws.selected.is_some(),ui_skin::primary(ui,"edit","Open Remote Designer").min_size(Vec2::new(ui.available_width(),34.))).clicked(){self.tab=3;}
                    if ui.add_enabled(self.ws.selected.is_some() && !self.project.base.is_empty(),
                        ui_skin::button(ui,"spark","Suggest layout…").min_size(Vec2::new(ui.available_width(),34.)))
                        .on_hover_text("Preview an automatic layout for this profile without changing it.").clicked() {
                        self.open_hybrid_preview();
                    }
                    if ui.add(ui_skin::button(ui,"palette","Manage appearance").min_size(Vec2::new(ui.available_width(),34.))).clicked(){self.tab=5;}
                });
            });
        });
    }
    fn contexts(&mut self, ui: &mut egui::Ui, activity: bool) {
        heading(
            ui,
            if activity { "Activities" } else { "Devices" },
            if activity {
                "Combine your devices and configure start and stop sequences."
            } else {
                "Manage the devices your PicoRem controls."
            },
        );
        self.stash();
        let contexts: Vec<_> = self
            .ws
            .contexts
            .iter()
            .filter(|c| c.activity() == activity)
            .map(|c| (c.id.clone(), c.project.name.clone(), c.description.clone()))
            .collect();
        ui.horizontal(|ui| {
            if ui
                .add(ui_skin::primary(
                    ui,
                    "plus",
                    if activity {
                        "Create activity"
                    } else {
                        "Add device"
                    },
                ))
                .clicked()
            {
                if activity {
                    self.activity_create = true;
                } else {
                    self.open_device_library();
                }
            }
            if !activity
                && ui
                    .add(ui_skin::button(ui, "folder", "Import profile…"))
                    .clicked()
            {
                self.open_profile();
            }
            if ui
                .add(ui_skin::button(ui, "download", "Recover from PicoRem"))
                .clicked()
            {
                self.open_recovery();
            }
        });
        if self.activity_create && activity {
            panel(ui, |ui| {
                ui.label("Activity name");
                ui.text_edit_singleline(&mut self.activity_name);
                let choices: Vec<_> = self
                    .ws
                    .contexts
                    .iter()
                    .filter(|c| !c.activity())
                    .map(|c| (c.id.clone(), c.project.name.clone()))
                    .collect();
                for (n, label) in [
                    "Primary device",
                    "Audio device (optional)",
                    "Display device (optional)",
                ]
                .iter()
                .enumerate()
                {
                    ui.label(*label);
                    egui::ComboBox::from_id_salt(("role", n))
                        .selected_text(
                            choices
                                .iter()
                                .find(|(id, _)| *id == self.roles[n])
                                .map(|(_, n)| n.as_str())
                                .unwrap_or("None"),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.roles[n], String::new(), "None");
                            for (id, name) in &choices {
                                ui.selectable_value(&mut self.roles[n], id.clone(), name);
                            }
                        });
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.roles[0].is_empty(), egui::Button::new("Create"))
                        .clicked()
                    {
                        let r = self.create_activity();
                        if let Some((plan, roles)) = self.report(r) {
                            let coverage = plan.coverage.summary();
                            self.add_context(plan.project, "Multi-device activity".into(), 2);
                            self.status = format!("Activity layout ready: {coverage}. Configure start and stop sequences.");
                            if let Some(c) = self.ws.contexts.last_mut() {
                                c.roles = roles;
                            }
                            self.activity_create = false;
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        self.activity_create = false;
                    }
                });
            });
        }
        if contexts.is_empty() {
            ui.label(if activity {
                "No activities. Add a device before creating one."
            } else {
                "No devices. Search the Device Library or import an existing profile."
            });
            return;
        }
        for (id, name, desc) in contexts {
            panel(ui, |ui| {
                ui.horizontal(|ui| {
                    ui_skin::icon_tile(ui, ui_skin::context_icon(&name, &desc, activity), 40.);
                    if ui
                        .selectable_label(
                            self.ws.selected.as_ref() == Some(&id),
                            RichText::new(name).size(17.).strong(),
                        )
                        .clicked()
                    {
                        self.select_context(id.clone());
                    }
                    ui.weak(desc);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(ui_skin::button(ui, "edit", "Design")).clicked() {
                            self.select_context(id.clone());
                            self.tab = 3;
                        }
                        if ui
                            .add(ui_skin::button(ui, "sync", "Review & sync"))
                            .clicked()
                        {
                            self.select_context(id.clone());
                            self.tab = 10;
                        }
                        if ui.add(ui_skin::button(ui, "spark", "Suggest layout…"))
                            .on_hover_text("Preview a hybrid layout for this device or activity; keep the current layout until you accept.")
                            .clicked()
                        {
                            if self.ws.selected.as_ref() != Some(&id) {
                                self.select_context(id.clone());
                            }
                            self.open_hybrid_preview();
                        }
                    });
                });
            });
        }
        if self
            .ws
            .contexts
            .iter()
            .any(|c| Some(&c.id) == self.ws.selected.as_ref() && c.activity() == activity)
        {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.project.name);
                if ui.add(ui_skin::button(ui, "grid", "Duplicate")).clicked() {
                    let mut p = self.project.clone();
                    p.name = workspace::clean_name(&format!("{} copy", p.name), 31);
                    let r = p.fork_identity();
                    if self.report(r).is_some() {
                        let metadata = self
                            .ws
                            .contexts
                            .iter()
                            .find(|c| Some(&c.id) == self.ws.selected.as_ref())
                            .map(|c| (c.hold.clone(), c.roles.clone()));
                        self.add_context(p, "Duplicated profile".into(), self.tab);
                        if let (Some((hold, roles)), Some(c)) =
                            (metadata, self.ws.contexts.last_mut())
                        {
                            c.hold = hold;
                            c.roles = roles;
                        }
                    }
                }
                if ui.button("Remove…").clicked() {
                    self.remove_confirm = self.ws.selected.clone();
                }
            });
            if self.remove_confirm.as_ref() == self.ws.selected.as_ref()
                && self.remove_confirm.is_some()
            {
                ui.horizontal(|ui| {
                    ui.label(
                        "Remove this local configuration? Installed profiles remain unchanged.",
                    );
                    if ui.button("Remove locally").clicked() {
                        let id = self.ws.selected.take();
                        self.ws.contexts.retain(|c| Some(&c.id) != id.as_ref());
                        self.remove_confirm = None;
                        self.project = Project::default();
                        self.selected = None;
                        self.page = 0;
                    }
                    if ui.button("Cancel").clicked() {
                        self.remove_confirm = None;
                    }
                });
            }
            if ui.button("Behavioral preview…").clicked() {
                self.sim_open = true;
            }
            if activity {
                self.activities(ui);
            }
        }
    }
    fn create_activity(&self) -> Result<(hybrid_layout::Plan, [String; 3])> {
        let mut p = self.ws.contexts.iter()
            .find(|c| c.id == self.roles[0] && !c.activity())
            .ok_or("Choose a primary device")?.project.clone();
        let navigation = hybrid_layout::Navigation::for_project(&p);
        // Match the primary's actual keypad first; other devices cannot
        // steal these bindings. Audio overrides volume only when available.
        hybrid_layout::fill_missing(&mut p)?;
        let mut origins = vec![hybrid_layout::Origin::Primary; layout::base_info(&p.base)?.names.len()];
        p.name = workspace::clean_name(&self.activity_name, 31);
        p.fork_identity()?;
        p.base = layout::set_activity(&p.base, true, &[], &[])?;
        for (role, id) in self.roles.iter().enumerate().skip(1) {
            if id.is_empty() { continue; }
            let c = self.ws.contexts.iter().find(|c| &c.id == id && !c.activity())
                .ok_or("Selected activity device is no longer available")?;
            let mut source = c.project.clone();
            hybrid_layout::fill_missing(&mut source)?;
            let before = origins.len();
            let indices = workspace::merge_commands(&mut p, &source)?;
            let origin = if role == 1 { hybrid_layout::Origin::Audio } else { hybrid_layout::Origin::Display };
            origins.resize(layout::base_info(&p.base)?.names.len(), origin);
            for &index in &indices {
                if index as usize >= before { origins[index as usize] = origin; }
            }
            if role == 1 {
                for n in [7, 11] {
                    let v = source.base[40 + n];
                    if let Some(&index) = indices.get(v as usize) {
                        p.base[40 + n] = index;
                    }
                }
            }
        }
        let plan = hybrid_layout::generate(&p, navigation, false, &origins)?;
        Ok((plan, self.roles.clone()))
    }
    fn open_profile(&mut self) {
        if let Some(p) = file_open(
            "Studio project or PicoRem profile",
            &["json", "pdp", "pdp2", "pdp3", "pdp4", "bin"],
        ) {
            let r = bounded(&p, 8 * 1024 * 1024).and_then(|b| self.load(&b));
            self.report(r);
        }
    }
    fn snapshot_bundle(&mut self) -> native_backup::Bundle {
        self.stash();
        native_backup::Bundle {
            workspace: self.ws.clone(),
            models: self.cat.models.clone(),
            staging: self.staging.clone(),
        }
    }
    fn readable_local(&self) -> bool {
        !self.workspace_read_error
            && self.catalog_error.is_none()
            && self.staging_error.is_none()
            && self.restore_error.is_none()
    }
    fn local_checkpoint(&mut self, label: &str) -> Result<PathBuf> {
        if self.workspace_read_error || self.restore_error.is_some() {
            return Err(
                "Workspace cannot be saved until its original or pending restore is recovered"
                    .into(),
            );
        }
        self.stash();
        let p = state_dir()
            .join("recovery")
            .join(format!("before-{label}-{}.json", uuid::Uuid::new_v4()));
        self.ws.save(&p)?;
        Ok(p)
    }
    fn apply_command_change(&mut self, next: Project, msg: String) -> Result<()> {
        let id = self
            .ws
            .selected
            .clone()
            .ok_or("Select a current configuration")?;
        self.local_checkpoint("command-edit")?;
        let mut w = self.ws.clone();
        w.contexts
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or("Current configuration missing")?
            .project = next.clone();
        w.save(&state_dir().join("studio-workspace.json"))?;
        self.last_saved = serde_json::to_vec(&w).map_err(|e| e.to_string())?;
        self.ws = w;
        self.project = next;
        self.clear_designer_selection();
        self.designer_history = Default::default();
        self.template_preview = None;
        self.hybrid_preview = None;
        self.reviewed = None;
        self.sync_confirm = false;
        self.confirm = false;
        self.macro_edit = None;
        self.macro_steps.clear();
        self.retain_edit = None;
        self.simulator = Default::default();
        self.sim_control = 0;
        self.command_confirm = false;
        self.command_name.clear();
        self.command_index = 0;
        self.command_replace = 0;
        self.status = msg;
        Ok(())
    }
    fn command_manager_window(&mut self, ctx: &egui::Context) {
        if !self.command_manager_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Profile commands").open(&mut open).default_width(690.).vscroll(true).show(ctx,|ui|{
            ui.heading(&self.project.name);
            ui.label("Edit the local command table. Existing controls and activity references are preserved; changes require Review & Sync to reach PicoRem.");
            let cmds=match command_manager::commands(&self.project){Ok(c)=>c,Err(e)=>{ui.label(e);return;}};
            if self.command_index>=cmds.len(){self.command_index=0;self.command_name.clear();}
            if self.command_name.is_empty(){self.command_name=cmds[self.command_index].name.clone();}
            let dead=command_manager::unused(&self.project).unwrap_or_default();
            ui.label(format!("{} / 128 commands · {} without direct or sequence references (including identical aliases)",cmds.len(),dead.len()));
            egui::ScrollArea::vertical().id_salt("command-manager-list").max_height(200.).show(ui,|ui|{
                for (n,c) in cmds.iter().enumerate(){
                    let k=match c.kind{0=>"IR",1=>"UDP",2=>"BLE GATT",3=>"Sequence",4=>"BLE HID",5=>"MQTT",_=>"Unknown"};
                    let label=format!("{} · {k} · {} uses{}",c.name,c.references.len(),if c.valid{""}else{" · Unsupported"});
                    if ui.selectable_label(n==self.command_index,label).clicked(){
                        self.command_index=n;self.command_name=c.name.clone();self.command_confirm=false;
                    }
                }
            });
            let idx=self.command_index;let cmd=&cmds[idx];
            ui.separator();
            ui.label(format!("{} — {} payload bytes",cmd.name,cmd.payload.len()));
            if cmd.references.is_empty(){ui.weak("No direct references. Identical signal aliases can share another control.");}
            else{egui::ScrollArea::vertical().id_salt("command-uses").max_height(90.).show(ui,|ui|{for used in &cmd.references{ui.label(used);}});}
            ui.horizontal_wrapped(|ui|{
                ui.label("Command name");ui.text_edit_singleline(&mut self.command_name);
                if ui.button("Rename").clicked(){
                    let mut p=self.project.clone();
                    let r=command_manager::rename(&mut p,idx,&self.command_name).and_then(|_|self.apply_command_change(p,"Command renamed; widget labels retained.".into()));
                    self.report(r);
                }
                if ui.add_enabled(cmd.kind!=3,egui::Button::new("Inspect signal")).clicked(){
                    let r=interop::recover_command(&cmd.name,"profile-signal",cmd.kind,&cmd.payload);
                    if let Some(v)=self.report(r){self.record_details=Some(v);}
                }
            });
            ui.separator();
            ui.heading("Replace or remove");
            ui.checkbox(&mut self.command_confirm,"Approve the selected local command replacement or removal");
            egui::ComboBox::from_id_salt("replace-profile-command").selected_text(cmds.get(self.command_replace).map(|c|c.name.as_str()).unwrap_or("Choose replacement")).show_ui(ui,|ui|{
                for (n,c) in cmds.iter().enumerate(){
                    if n!=idx && c.valid && (c.kind==3)==(cmd.kind==3){
                        if ui.selectable_value(&mut self.command_replace,n,&c.name).changed(){self.command_confirm=false;}
                    }
                }
            });
            let replacement=cmds.get(self.command_replace).filter(|c|c.valid&&self.command_replace!=idx&&(cmd.kind==3)==(c.kind==3));
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.command_confirm&&cmd.kind!=3&&replacement.is_some(),egui::Button::new("Copy replacement signal")).on_hover_text("Keep this command's name and every assignment; change only its signal.").clicked(){
                    let c=replacement.unwrap();let mut p=self.project.clone();
                    let r=command_manager::replace_signal(&mut p,idx,c.kind,&c.payload).and_then(|_|self.apply_command_change(p,"Signal replaced; every reference preserved.".into()));self.report(r);
                }
                if ui.add_enabled(self.command_confirm&&replacement.is_some(),egui::Button::new("Redirect uses & remove selected")).clicked(){
                    let mut p=self.project.clone();let r=command_manager::redirect_and_remove(&mut p,idx,self.command_replace).and_then(|_|self.apply_command_change(p,"All references redirected and selected command removed.".into()));self.report(r);
                }
            });
            let catalog_selection=self.model.and_then(|n|self.cat.models.get(n)).filter(|m|m.source!="synthetic-demo").and_then(|m|{
                let selected:Vec<_>=m.commands.iter().enumerate().filter(|(j,_)|self.chosen.get(*j)==Some(&true)).map(|(_,v)|v.clone()).collect();
                if selected.len()==1{Some((format!("{} {}",m.brand,m.model),selected[0].clone()))}else{None}
            });
            if let Some((model,record))=catalog_selection{
                ui.label(format!("Checked library command: {model} / {}",record["name"].as_str().unwrap_or("Command")));
                if ui.add_enabled(self.command_confirm&&cmd.kind!=3&&encode(&record).is_ok(),egui::Button::new("Replace selected signal from library")).clicked(){
                    let mut p=self.project.clone();let r=command_manager::replace_from(&mut p,idx,&record).and_then(|_|self.apply_command_change(p,"Library signal applied; mappings retained.".into()));self.report(r);
                }
            }else{ui.weak("For a new signal, check exactly one command in Device Library, then reopen this manager.");}
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.command_confirm&&cmd.references.is_empty()&&cmds.len()>1,egui::Button::new("Remove unused selected")).clicked(){
                    let mut p=self.project.clone();let r=command_manager::remove(&mut p,idx).and_then(|_|self.apply_command_change(p,"Unused command removed.".into()));self.report(r);
                }
                if ui.add_enabled(self.command_confirm&&!dead.is_empty()&&dead.len()<cmds.len(),egui::Button::new(format!("Prune {} unreachable commands",dead.len()))).clicked(){
                    let mut p=self.project.clone();let r=command_manager::prune(&mut p).and_then(|n|self.apply_command_change(p,format!("Removed {n} unreachable commands; all assignments preserved.")));self.report(r);
                }
            });
            ui.separator();
            ui.heading("Repair missing assignments");
            ui.label("Repair only missing or unsupported leaf key/navigation mappings with unambiguous signals; do not alter working mappings or macros.");
            if ui.button("Repair using profile commands").clicked(){
                let mut p=self.project.clone();let r=command_manager::repair(&mut p,&[]).and_then(|changes|if changes.is_empty(){self.status="No unambiguous repairs found.".into();Ok(())}else{self.apply_command_change(p,format!("Repaired: {}",changes.join(", ")))});
                self.report(r);
            }
        });
        self.command_manager_open = open;
        if !open {
            self.command_confirm = false;
        }
    }
    fn commit_learned(&mut self, next: learned::Store, checkpoint: bool) -> Result<()> {
        learned::validate(&next)?;
        if self.workspace_read_error || self.restore_error.is_some() {
            return Err("Repair the unreadable workspace before editing learned commands".into());
        }
        if checkpoint {
            self.local_checkpoint("learned-edit")?;
        } else {
            self.stash();
        }
        let mut w = self.ws.clone();
        w.learned = next;
        if serde_json::to_vec(&w).map_err(|e| e.to_string())?.len() > 128 * 1024 * 1024 {
            return Err("Learned library would exceed workspace size limit".into());
        }
        w.save(&state_dir().join("studio-workspace.json"))?;
        self.last_saved = serde_json::to_vec(&w).map_err(|e| e.to_string())?;
        self.ws = w;
        Ok(())
    }
    fn learned_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(format!("Learned IR library · {} records",self.ws.learned.len())).default_open(true).show(ui,|ui|{
            ui.label("Manage imported captures and recorded codes locally. PicoRem hardware capture is a separate firmware function.");
            ui.horizontal_wrapped(|ui|{
                if ui.button("Import capture / Pronto file…").clicked(){
                    if let Some(p)=file_open("Learned IR source",&["ir","pronto","hex","txt","csv","girr","xml","json"]){
                        let r=(||->Result<usize>{
                            let raw=bounded(&p,16*1024*1024)?;let content=std::str::from_utf8(&raw).map_err(|e|e.to_string())?;
                            let models=sources::parse(&p.to_string_lossy(),content.trim_start_matches('\u{feff}'),"user imported learned IR")?;
                            let mut next=self.ws.learned.clone();let mut count=0;
                            for m in &models{count+=learned::add_model(&mut next,m,&(0..m.commands.len()).collect::<Vec<_>>())?;}
                            self.commit_learned(next,false)?;Ok(count)
                        })();
                        if let Some(n)=self.report(r){self.status=format!("Imported {n} new learned IR records.");}
                    }
                }
                if ui.button("Paste Pronto…").clicked(){self.pronto_open=true;}
                if ui.add_enabled(!self.ws.learned.is_empty(),egui::Button::new("Copy learned records to local catalog")).clicked(){
                    let mut cat=Catalog{models:self.cat.models.clone()};
                    let r=cat.add_models(learned::record_models(&self.ws.learned)).and_then(|n|self.commit_catalog(cat.models).map(|_|n));
                    if let Some(n)=self.report(r){self.status=format!("Copied {n} learned models to the local catalog; learned originals retained.");}
                }
            });
            ui.horizontal(|ui|{ui.label("Find learned");ui.text_edit_singleline(&mut self.learned_query);});
            let q=self.learned_query.to_lowercase();
            let rows:Vec<_>=self.ws.learned.iter().filter(|(_,e)|format!("{} {} {}",e.record["name"],e.source,e.path).to_lowercase().contains(&q)).map(|(id,e)|(id.clone(),e.record["name"].as_str().unwrap_or("Command").to_owned())).collect();
            egui::ScrollArea::vertical().id_salt("learned-list").max_height(150.).show_rows(ui,24.,rows.len(),|ui,range|{
                for n in range{
                    let (id,name)=&rows[n];
                    if ui.selectable_label(self.learned_id.as_ref()==Some(id),name).clicked(){self.learned_id=Some(id.clone());self.learned_name=name.clone();self.learned_confirm=false;}
                }
            });
            if let Some(id)=self.learned_id.clone(){
                if let Some(e)=self.ws.learned.get(&id).cloned(){
                    ui.weak(format!("{} · {}",e.source,e.path));
                    ui.horizontal_wrapped(|ui|{
                        ui.text_edit_singleline(&mut self.learned_name);
                        if ui.button("Rename").clicked(){
                            let mut next=self.ws.learned.clone();let r=learned::rename(&mut next,&id,&self.learned_name).and_then(|_|self.commit_learned(next,true));if self.report(r).is_some(){self.status="Learned command renamed.".into();}
                        }
                        if ui.button("Inspect").clicked(){self.record_details=Some(e.record.clone());}
                        if ui.add_enabled(encode(&e.record).is_ok()&&self.worker.is_none()&&self.db_load.is_none(),egui::Button::new("Test via Device Library…")).clicked(){
                            let model=learned::record_models(&learned::Store::from([(id.clone(),e.clone())])).remove(0);
                            let existing=self.cat.models.iter().position(|m|m.source==model.source&&m.path==model.path&&m.commands==model.commands);
                            let n=if let Some(n)=existing{n}else{self.cat.models.push(model);self.cat.models.len()-1};
                            self.set_library_scope(LibraryScope::Local);self.library_tool=None;self.select_model(n);self.live_index=0;self.live_dialog=true;
                        }
                        if ui.add_enabled(self.ws.selected.is_some()&&encode(&e.record).is_ok(),egui::Button::new("Add to current profile")).clicked(){
                            let mut p=self.project.clone();let r=encode(&e.record).and_then(|(k,b)|workspace::append_command(&mut p,e.record["name"].as_str().unwrap_or("Learned"),k,&b)).and_then(|_|self.apply_command_change(p,"Learned signal added; assign it in Remote Designer.".into()));
                            self.report(r);
                        }
                    });
                    ui.checkbox(&mut self.learned_confirm,"Approve removing selected learned record (existing profiles unchanged)");
                    if ui.add_enabled(self.learned_confirm,egui::Button::new("Remove learned record")).clicked(){
                        let mut next=self.ws.learned.clone();next.remove(&id);let r=self.commit_learned(next,true);
                        if self.report(r).is_some(){self.learned_id=None;self.learned_confirm=false;self.status="Removed learned record; existing profile payloads unchanged.".into();}
                    }
                }
            }
        });
    }
    fn commit_catalog(&mut self, models: Vec<picorem_studio::catalog::Model>) -> Result<()> {
        if self.catalog_error.is_some() || self.restore_error.is_some() {
            return Err("Repair or restore the unreadable catalog before editing".into());
        }
        let cat = Catalog { models };
        let bytes = serde_json::to_vec(&cat).map_err(|e| e.to_string())?;
        if bytes.len() > 128 * 1024 * 1024 {
            return Err("Local catalog exceeds 128 MiB limit".into());
        }
        native_backup::write_atomic(&state_dir().join("catalog.json"), &bytes)?;
        self.cat = cat;
        Ok(())
    }
    fn local_catalog_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = &self.catalog_error {
            ui.colored_label(Color32::LIGHT_RED,format!("Original local catalog could not be read: {e}. Use native restore or repair the file."));
        }
        egui::CollapsingHeader::new("Manage selected local model").default_open(true).show(ui,|ui|{
            ui.label("Removes the opened/imported copy only. Searchable source databases, staged models, learned records and configured profiles remain unchanged.");
            if let Some(idx)=self.model{
                if let Some(m)=self.cat.models.get(idx){
                    ui.label(format!("{} {} · {} commands",m.brand,m.model,m.commands.len()));
                    ui.checkbox(&mut self.catalog_remove_confirm,"Approve removing this local model copy");
                    let ready=self.db_load.is_none()&&self.db_worker.is_none()&&self.coverage_worker.is_none()&&self.worker.is_none();
                    if ui.add_enabled(ready&&self.catalog_remove_confirm,egui::Button::new("Remove local copy")).clicked(){
                        let r=(||{
                            let p=state_dir().join("recovery").join(format!("before-catalog-remove-{}.json",uuid::Uuid::new_v4()));
                            native_backup::write_atomic(&p,&serde_json::to_vec(&self.cat).map_err(|e|e.to_string())?)?;
                            let mut next=self.cat.models.clone();next.remove(idx);
                            self.commit_catalog(next)
                        })();
                        if self.report(r).is_some(){self.model=None;self.chosen.clear();self.observations.clear();self.db_alternatives.clear();self.live_dialog=false;self.live_tested=None;self.catalog_remove_confirm=false;self.status="Local model copy removed; index and profiles untouched.".into();}
                    }
                }
            }else{ui.weak("Choose a model below.");}
        });
    }
    fn restore_local_bundle(&mut self, incoming: &native_backup::Bundle) -> Result<PathBuf> {
        let normal = self.readable_local();
        if self.restore_error.is_some() {
            return Err("Restart to recover the pending restore journal before continuing.".into());
        }
        if !normal
            && !(self.restore_mode == native_backup::Mode::Replace
                && self.restore_domain == native_backup::Domain::All)
        {
            return Err("Unreadable local domain: only explicit full replacement from a verified backup is allowed; prior raw files will be retained.".into());
        }
        let current = self.snapshot_bundle();
        let next = if normal {
            current.restore_candidate(incoming, self.restore_domain, self.restore_mode)?
        } else {
            incoming.clone()
        };
        if normal {
            let p = state_dir().join("recovery").join(format!(
                "before-workspace-restore-{}.json",
                uuid::Uuid::new_v4()
            ));
            native_backup::write_atomic(&p, &current.encode()?)?;
        }
        let recovery = native_backup::commit(&state_dir(), &next);
        let recovery = match recovery {
            Ok(p) => p,
            Err(e) => {
                if state_dir().join(".native-restore-pending").exists() {
                    self.restore_error = Some(e.clone());
                    self.workspace_read_error = true;
                }
                return Err(e);
            }
        };
        self.ws = next.workspace;
        self.dark = self.ws.dark;
        self.last_saved = serde_json::to_vec(&self.ws).map_err(|e| e.to_string())?;
        self.cat = Catalog {
            models: next.models,
        };
        self.staging = next.staging;
        self.catalog_error = None;
        self.staging_error = None;
        self.workspace_read_error = false;
        self.project = self
            .ws
            .contexts
            .iter()
            .find(|c| Some(&c.id) == self.ws.selected.as_ref())
            .map(|c| c.project.clone())
            .unwrap_or_default();
        self.page = 0;
        self.selected = None;
        self.key_selected = None;
        self.drag = None;
        self.path = None;
        self.command_manager_open = false;
        self.command_confirm = false;
        self.command_name.clear();
        self.preview = false;
        self.sim_open = false;
        self.simulator = Default::default();
        self.macro_edit = None;
        self.macro_steps.clear();
        self.retain_edit = None;
        self.model = None;
        self.chosen.clear();
        self.catalog_supported.clear();
        self.catalog_hybrid = None;
        self.hybrid_preview = None;
        self.observations.clear();
        self.db_alternatives.clear();
        self.live_dialog = false;
        self.live_tested = None;
        self.learned_id = None;
        self.designer_wall = None;
        self.show_preview_wall = true;
        self.reviewed = None;
        self.sync_confirm = false;
        self.confirm = false;
        Ok(recovery)
    }
    fn native_backup_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Complete native workspace");
        ui.label("Profiles, activities, PDP4 designs, preview wallpaper, preferences, learned IR, staged IR and local catalog. Source indexes, external archives and session credentials remain separate.");
        if let Some(e) = &self.restore_error {
            ui.colored_label(Color32::LIGHT_RED,format!("Pending restore could not be recovered: {e}. Restart after resolving the file issue. Saves are blocked."));
        }
        let ready = self.worker.is_none()
            && self.db_worker.is_none()
            && self.db_load.is_none()
            && self.coverage_worker.is_none();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    ready && self.readable_local(),
                    egui::Button::new("Export complete native backup…"),
                )
                .clicked()
            {
                if let Some(p) = file_save("PicoRem-native-workspace.json", "json") {
                    let b = self.snapshot_bundle();
                    let r = b.encode().and_then(|b| native_backup::write_atomic(&p, &b));
                    if self.report(r).is_some() {
                        self.status = "Complete native backup saved and checksummed.".into();
                    }
                }
            }
            if ui
                .add_enabled(
                    ready && self.restore_error.is_none(),
                    egui::Button::new("Open native backup for restore…"),
                )
                .clicked()
            {
                if let Some(p) = file_open("Complete native workspace", &["json"]) {
                    let r = native_backup::bounded(&p, native_backup::MAX_BACKUP)
                        .and_then(|b| native_backup::Bundle::decode(&b));
                    if let Some(b) = self.report(r) {
                        self.restore_bundle = Some(b);
                        self.restore_domain = native_backup::Domain::All;
                        self.restore_mode = native_backup::Mode::Merge;
                        self.restore_confirm = false;
                    }
                }
            }
        });
        if let Some(b) = &self.restore_bundle {
            ui.label(format!(
                "Backup verified: {} configurations · {} local models · {} learned · {} staged",
                b.workspace.contexts.len(),
                b.models.len(),
                b.workspace.learned.len(),
                b.staging.models.len()
            ));
            let old = (self.restore_domain, self.restore_mode);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut self.restore_domain,
                    native_backup::Domain::All,
                    "Everything",
                );
                ui.selectable_value(
                    &mut self.restore_domain,
                    native_backup::Domain::Configurations,
                    "Configurations & preferences",
                );
                ui.selectable_value(
                    &mut self.restore_domain,
                    native_backup::Domain::Ir,
                    "Device library & IR data",
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(
                    &mut self.restore_mode,
                    native_backup::Mode::Merge,
                    "Merge (reject conflicts)",
                );
                ui.radio_value(
                    &mut self.restore_mode,
                    native_backup::Mode::Replace,
                    "Replace selected domain",
                );
            });
            if old != (self.restore_domain, self.restore_mode) {
                self.restore_confirm = false;
            }
            ui.checkbox(&mut self.restore_confirm,"Approve restoring the selected local domain. Previous files will be retained in workspace/recovery; PicoRem is not changed.");
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        ready && self.restore_confirm && self.restore_error.is_none(),
                        egui::Button::new("Restore selected domain"),
                    )
                    .clicked()
                {
                    let b = self.restore_bundle.take().unwrap();
                    let r = self.restore_local_bundle(&b);
                    match r {
                        Ok(path) => {
                            set_theme(ui.ctx(), self.dark);
                            self.status = format!(
                                "Native backup restored. Prior files saved in {}",
                                path.display()
                            );
                            self.restore_confirm = false;
                        }
                        Err(e) => {
                            self.status = format!("Restore failed: {e}");
                            self.restore_bundle = Some(b);
                            self.restore_confirm = false;
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.restore_bundle = None;
                    self.restore_confirm = false;
                }
            });
        }
    }
    fn catalog_backup_idle(&self) -> bool {
        self.worker.is_none() && self.db_worker.is_none() && self.coverage_worker.is_none()
            && self.db_load.is_none() && self.db_count_worker.is_none() && !self.search_busy()
    }
    fn start_index_backup(&mut self, selected: PathBuf, restore: bool) {
        if !self.catalog_backup_idle() { return; }
        let active = state_dir().join("catalog.sqlite3");
        let (source, destination) = if restore { (selected, active) } else { (active, selected) };
        let (tx, rx) = mpsc::channel();
        self.db_worker = Some(rx);
        self.db_backup_job = Some(restore);
        self.status = if restore { "Verifying and restoring indexed catalog…" } else { "Creating verified SQLite catalog backup…" }.into();
        std::thread::spawn(move || {
            let result = catalog_db::backup_index(&source, &destination).map(|r| {
                let prior = r.previous.map(|p| format!(" Previous database retained at {}.", p.display())).unwrap_or_default();
                let harmony = if r.deferred > 0 { format!(" {} deferred Harmony models; keep/remount the external archive separately.", r.deferred) } else { String::new() };
                format!("Catalog {}: {} models · {:.1} MiB · {}.{prior}{harmony}",
                    if restore { "restored" } else { "exported" }, r.models, r.bytes as f64 / 1048576., destination.display())
            });
            let _ = tx.send(result);
        });
    }
    fn indexed_catalog_backup_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Indexed IR catalog");
        let file = state_dir().join("catalog.sqlite3");
        let indexed = file.is_file();
        if indexed && self.db_inventory.is_empty() && self.db_catalog_count.is_none() && self.catalog_backup_idle() {
            let (tx,rx)=mpsc::channel();
            let file=file.clone();
            self.db_count_worker=Some(rx);
            std::thread::spawn(move||{let _=tx.send(catalog_db::model_count(&file));});
        }
        let ready = self.catalog_backup_idle();
        if let Ok(meta) = std::fs::metadata(&file) {
            let count = if !self.db_inventory.is_empty() {
                format!("{} models", self.db_inventory.iter().map(|x| x.models).sum::<usize>())
            } else {
                match &self.db_catalog_count {
                    Some(Ok(n))=>format!("{n} models"),
                    Some(Err(e))=>format!("Model count unavailable: {e}"),
                    None if self.db_count_worker.is_some()=>"Counting models…".into(),
                    None=>"Model count pending".into(),
                }
            };
            ui.label(format!("{count} · {:.1} MiB on disk", meta.len() as f64 / 1048576.));
            if ui.add_enabled(ready,egui::Button::new("Refresh catalog count")).clicked(){
                self.db_catalog_count=None;
                self.db_inventory.clear();
            }
        } else {
            ui.label("No indexed catalog installed.");
        }
        ui.weak("A SQLite backup includes all indexed commands, provenance and validation records. Keep any external Harmony archive separately; local profiles and imported JSON records are backed up in the native workspace.");
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(ready && indexed, ui_skin::button(ui, "upload", "Export complete indexed catalog…")).clicked() {
                if let Some(p) = file_save("PicoRem-catalog.sqlite3", "sqlite3") {
                    self.start_index_backup(p, false);
                }
            }
            if ui.add_enabled(ready, ui_skin::button(ui, "download", "Restore indexed catalog…")).clicked() {
                self.db_restore_path = file_open("PicoRem indexed catalog backup", &["sqlite3", "sqlite", "db"]);
            }
        });
        let mut restore = None;
        let mut cancel = false;
        if let Some(p) = &self.db_restore_path {
            ui.colored_label(IRIS, "Replace the indexed database locally? Your previous database will be retained as a separate file. Profiles, learned IR and local JSON records remain unchanged.");
            ui.label(p.display().to_string());
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(ready, ui_skin::primary(ui, "check", "Restore & verify")).clicked() { restore = Some(p.clone()); }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
        }
        if let Some(p) = restore {
            self.db_restore_path = None;
            self.start_index_backup(p, true);
        } else if cancel {
            self.db_restore_path = None;
        }
        if self.db_backup_job.is_some() {
            ui.horizontal(|ui| { ui.spinner(); ui.label("Validating and copying the database. Keep Studio open."); });
        }
    }
    fn backup(&mut self, ui: &mut egui::Ui) {
        heading(
            ui,
            "Backup & Recovery",
            "Preserve your configuration and restore profiles.",
        );
        self.native_backup_ui(ui);
        ui.separator();
        self.indexed_catalog_backup_ui(ui);
        ui.separator();
        if ui.button("Export workspace backup…").clicked() {
            self.stash();
            if let Some(p) = file_save("PicoRem-workspace.json", "json") {
                let r = self.ws.save(&p);
                if self.report(r).is_some() {
                    self.status = "Workspace backup saved".into();
                }
            }
        }
        if ui.button("Import workspace backup…").clicked() {
            if let Some(p) = file_open("Workspace backup", &["json"]) {
                let r =
                    bounded(&p, 128 * 1024 * 1024).and_then(|b| workspace::Workspace::decode(&b));
                if let Some(w) = self.report(r) {
                    self.stash();
                    let n = self.merge_workspace(w);
                    self.status =
                        format!("Imported {n} new configurations; existing profiles retained.");
                }
            }
        }
        ui.separator();
        ui.heading("Python Studio interchange");
        if ui
            .button("Import combined Python workspace backup…")
            .clicked()
        {
            if let Some(p) = file_open("Python workspace backup", &["json"]) {
                let r = bounded(&p, 48 * 1024 * 1024)
                    .and_then(|b| interop::decode_python_bundle(&b))
                    .and_then(|(w, errors)| self.migrate_bundle(w, errors));
                if let Some(n) = self.report(r) {
                    self.status=format!("Imported {n} new configurations and original IR data; existing configurations retained. See migration report.");
                }
            }
        }
        if ui.button("Migrate Python Studio workspace…").clicked() {
            if let Some(s) = file_open("Python settings.json or settings backup", &["json"]) {
                if let Some(i) = file_open("Python ir.json or IR backup", &["json"]) {
                    let r = (|| {
                        let settings = serde_json::from_slice(&bounded(&s, 64 * 1024 * 1024)?)
                            .map_err(|e| e.to_string())?;
                        let ir = serde_json::from_slice(&bounded(&i, 128 * 1024 * 1024)?)
                            .map_err(|e| e.to_string())?;
                        workspace::Workspace::import_legacy(settings, ir)
                    })()
                    .and_then(|(w, errors)| self.migrate_bundle(w, errors));
                    if let Some(n) = self.report(r) {
                        self.status=format!("Migrated {n} configurations. Original JSON retained; see import report.");
                    }
                }
            }
        }
        if ui
            .add_enabled(
                self.ws.legacy_settings.is_some() && self.ws.legacy_ir.is_some(),
                egui::Button::new("Export original combined Python backup…"),
            )
            .clicked()
        {
            if let Some(p) = file_save("PicoRem-Python-workspace.json", "json") {
                let r = interop::encode_python_bundle(&self.ws).and_then(|b| write_new(&p, &b));
                if self.report(r).is_some() {
                    self.status =
                        "Original imported Python workspace exported (not current PDP4 edits)."
                            .into();
                }
            }
        }
        if ui
            .add_enabled(
                !self.ws.contexts.is_empty() && self.staging_error.is_none(),
                egui::Button::new("Export current configurations for Python…"),
            )
            .clicked()
        {
            self.stash();
            if let Some(p) = file_save("PicoRem-Python-compatible-workspace.json", "json") {
                let r = interop::project_python_workspace(&self.ws, &self.staging)
                    .and_then(|b| write_new(&p, &b));
                if self.report(r).is_some() {
                    self.status="Python compatibility backup saved. Keep the native backup for full PDP4 fidelity.".into();
                }
            }
        }
        ui.weak("Current Python export preserves command payloads, physical/navigation keys, activity sequences and staged models. PDP4 styling/grid, page links, gestures (converted to tiles), wallpaper and native-only metadata require the native backup.");
        for e in &self.migration_errors {
            ui.colored_label(Color32::from_rgb(215, 164, 70), e);
        }
        ui.separator();
        if ui
            .button("Export imported Python settings and IR originals…")
            .clicked()
        {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let r = (|| {
                    for (name, value) in [
                        ("python-settings.json", &self.ws.legacy_settings),
                        ("python-ir.json", &self.ws.legacy_ir),
                    ] {
                        if let Some(value) = value {
                            let p = dir.join(name);
                            let mut f = std::fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(p)
                                .map_err(|e| e.to_string())?;
                            use std::io::Write;
                            f.write_all(
                                &serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
                            )
                            .map_err(|e| e.to_string())?;
                        }
                    }
                    Ok(())
                })();
                self.report(r);
            }
        }
        if ui
            .button("Recover devices and activities from PicoRem…")
            .clicked()
        {
            self.open_recovery();
        }
        ui.separator();
        ui.heading("Physical remote backup");
        if ui
            .add_enabled(
                self.worker.is_none(),
                egui::Button::new("Read complete PicoRem backup…"),
            )
            .clicked()
        {
            self.run(|c| backup::capture(c).map(|s| Worker::Snapshot(s, false)));
        }
        if ui
            .add_enabled(
                self.worker.is_none(),
                egui::Button::new("Export Python-compatible device backup…"),
            )
            .clicked()
        {
            self.run(|c| backup::capture(c).map(|s| Worker::Snapshot(s, true)));
        }
        ui.checkbox(&mut self.confirm,"Approve restoring profile identities, wallpaper slots and power settings to the connected PicoRem");
        if ui
            .add_enabled(
                self.confirm && self.worker.is_none(),
                egui::Button::new("Restore Python or native device backup…"),
            )
            .clicked()
        {
            if let Some(p) = file_open("Python or native device backup", &["json"]) {
                let r = bounded(&p, 32 * 1024 * 1024).and_then(|b| backup::decode_snapshot(&b));
                if let Some(s) = self.report(r) {
                    self.run(move |c| {
                        let msg = backup::restore(c, s)?;
                        Ok(mutation(c, msg))
                    });
                }
            }
        }
        if ui.button("Export imported/opened IR records (JSON)…").clicked() {
            if let Some(p) = file_save("PicoRem-catalog.json", "json") {
                let r = serde_json::to_vec_pretty(&self.cat)
                    .map_err(|e| e.to_string())
                    .and_then(|b| write_new(&p, &b));
                self.report(r);
            }
        }
    }
    fn merge_workspace(&mut self, w: workspace::Workspace) -> usize {
        self.stash();
        let mut n = 0;
        let selected = w.selected.clone();
        if self.ws.preview_wallpaper.is_none() {
            self.ws.preview_wallpaper = w.preview_wallpaper.clone();
            self.designer_wall = None;
        }
        for c in w.contexts {
            if let Some(existing) = self.ws.contexts.iter_mut().find(|x| x.id == c.id) {
                for (key, value) in c.hold {
                    existing.hold.entry(key).or_insert(value);
                }
            } else {
                self.ws.contexts.push(c);
                n += 1;
            }
        }
        if self.ws.selected.is_none() {
            if let Some(id) = selected {
                self.select_context(id);
            }
        }
        if w.legacy_settings.is_some() {
            self.ws.simulation_power = w.simulation_power;
            self.ws.legacy_settings = w.legacy_settings;
        }
        for (id, e) in w.learned {
            self.ws.learned.entry(id).or_insert(e);
        }
        if w.legacy_ir.is_some() {
            self.ws.legacy_ir = w.legacy_ir;
        }
        n
    }
    fn settings(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Settings", "Studio preferences and portable data.");
        ui.horizontal(|ui| {
            ui.label("Desktop theme");
            let old = self.dark;
            ui.selectable_value(&mut self.dark, true, "Dark");
            ui.selectable_value(&mut self.dark, false, "Light");
            if old != self.dark {
                set_theme(ui.ctx(), self.dark);
            }
        });
        ui.label(format!("Workspace directory: {}", state_dir().display()));
        ui.collapsing("Offline preview wallpaper", |ui|{
            ui.label("PC preview only; current PDP4 firmware uses a flat canvas. This does not change PicoRem.");
            ui.horizontal_wrapped(|ui|{
                ui.selectable_value(&mut self.wallpaper_fit,false,"Fill");
                ui.selectable_value(&mut self.wallpaper_fit,true,"Fit");
                if ui.button("Choose wallpaper…").clicked(){if let Some(path)=file_open("Local preview wallpaper",&["png","jpg","jpeg","ico","bmp"]){
                    let r=appearance::prepare(&path,self.wallpaper_fit,self.wallpaper_anchor);
                    if let Some(pixels)=self.report(r){
                        use base64::Engine;
                        self.ws.preview_wallpaper=Some(base64::engine::general_purpose::STANDARD.encode(pixels));self.designer_wall=None;self.show_preview_wall=true;
                    }
                }}
                if ui.button("Clear wallpaper").clicked(){self.ws.preview_wallpaper=None;self.designer_wall=None;self.show_preview_wall=false;}
            });
        });
        ui.collapsing("Offline simulation power timers", |ui| {
            ui.label("PC preview only. Zero disables a state; no device settings are changed.");
            for (name, value) in [
                ("Dim", &mut self.ws.simulation_power.dim),
                ("Sleep", &mut self.ws.simulation_power.sleep),
                ("Dormant", &mut self.ws.simulation_power.dormant),
            ] {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.add(egui::DragValue::new(value).range(0..=86400).suffix(" s"));
                });
            }
        });
        if self.workspace_read_error {
            ui.colored_label(Color32::YELLOW,"Workspace could not be read. Autosave disabled; export a backup before moving the damaged file.");
        }
        if ui.button("Manage remote power policy").clicked() {
            self.tab = 6;
        }
    }
    fn sync_review(&mut self, ui: &mut egui::Ui) {
        heading(
            ui,
            "Review & Sync",
            "Compare the proposed assignments with the saved remote profile before installing.",
        );
        self.connection_panel(ui);
        self.stash();
        let idle = self.worker.is_none();
        ui.add_enabled_ui(idle,|ui|{
            device_panel(ui, |ui|{
                ui.heading("Configurations to sync");
                let old=self.sync_mode;
                ui.horizontal_wrapped(|ui|{
                    ui.selectable_value(&mut self.sync_mode,0,"Selected configuration");
                    ui.selectable_value(&mut self.sync_mode,1,"All configurations");
                    ui.selectable_value(&mut self.sync_mode,2,"Original PDP2 / PDP3 / PDP4 file");
                });
                if old!=self.sync_mode {self.reviewed=None;self.sync_confirm=false;self.make_active=false;}
                if self.sync_mode==2 {
                    if ui.button("Choose exact profile package…").clicked(){
                        if let Some(path)=file_open("Original profile package",&["pdp","pdp2","pdp3","pdp4","bin"]){
                            let result=bounded(&path,layout::MAX as u64).and_then(|b|{device::image_meta(&b)?;Ok(b)});
                            if let Some(b)=self.report(result){self.raw_package=Some(b);self.reviewed=None;self.sync_confirm=false;}
                        }
                    }
                    if let Some(b)=&self.raw_package{if let Ok(m)=device::image_meta(b){ui.label(format!("{} · {} bytes · exact original format",m.name,b.len()));}}
                } else if self.sync_mode==0 {
                    if self.ws.selected.is_some(){ui.label(RichText::new(&self.project.name).strong());}else{ui.label("No configuration selected. Choose a device or activity first.");}
                    if ui.button("Choose a device").clicked(){self.tab=1;}
                } else{ui.label(format!("{} local configurations",self.ws.contexts.len()));}
            });
            let images:Result<Vec<Vec<u8>>> = match self.sync_mode {
                2=>self.raw_package.clone().map(|b|vec![b]).ok_or("Choose an original package.".into()),
                1=>if self.ws.contexts.is_empty(){Err("Add a configuration first.".into())}else{
                    self.ws.contexts.iter().map(|c|c.project.compile().map_err(|e|format!("{}: {e}",c.project.name))).collect()},
                _=>if self.ws.selected.is_none()||self.project.base.is_empty(){Err("Add commands to the selected configuration first.".into())}else{self.project.compile().map(|b|vec![b])}
            };
            let Ok(images)=images else {ui.label(images.unwrap_err());return;};
            for b in &images{if let Ok(m)=device::image_meta(b){ui.label(format!("{} · {} commands · {} bytes · CRC {:08X}",m.name,m.count,b.len(),crc32fast::hash(b)));}}
            ui.horizontal_wrapped(|ui|{
                if ui.button("Review saved profiles").clicked(){
                    let b=images.clone();self.run(move|c|{let(d,r)=device::review(c,&b)?;Ok(Worker::Reviewed(d,r,b))});
                }
                if ui.button("Validate without writing").clicked(){
                    let b=images.clone();self.run(move|c|{let mut reports=Vec::new();for image in &b{device::check_route_support(image,c.info()?.caps)?;reports.push(c.transfer(image,false)?);}Ok(Worker::Message(reports.join(" · ")))});
                }
            });
            let valid=self.reviewed.as_ref().is_some_and(|(_,_,b)|*b==images);
            if !valid {self.sync_confirm=false;ui.label("Review the current target before installing. Changes to the project require a new review.");return;}
            let (directory,reviews,_)=self.reviewed.as_ref().unwrap();
            ui.add_space(8.);
            let free=usize::from(directory.capacity).saturating_sub(directory.entries.len());
            let ids:BTreeSet<_>=reviews.iter().map(|r|r.identity).collect();
            let new_slots=ids.iter().filter(|id|!directory.entries.iter().any(|e| &e.identity==*id)).count();
            let capacity_ok=new_slots<=free && ids.len()==reviews.len();
            let identical=reviews.iter().filter(|r|r.status=="Identical package").count();
            ui.label(format!("Remote: {} of {} slots occupied · {free} free · {new_slots} new slots needed · {identical} identical configurations",directory.entries.len(),directory.capacity));
            if !capacity_ok {
                self.sync_confirm=false;
                ui.colored_label(IRIS, "Insufficient profile slots or duplicate identities. Adjust the selection before installing.");
            } else {
                ui.weak(format!("{} slots will remain free after installation.",free-new_slots));
            }
            for (i,r) in reviews.iter().enumerate(){
                ui.push_id(("profile-review",i),|ui|{
                    egui::CollapsingHeader::new(format!("{} — {}",r.name,r.status)).default_open(reviews.len()==1).show(ui,|ui|{
                        let changed=r.keys.iter().filter(|row|row.change!="Unchanged").count();
                        egui::CollapsingHeader::new(format!("Physical keys ({changed} changed)")).default_open(changed>0).show(ui,|ui|{
                            egui::Grid::new("key-comparison").striped(true).num_columns(4).show(ui,|ui|{
                                for h in ["Physical key","Saved remote","Proposed","Change"]{ui.strong(h);}ui.end_row();
                                for row in &r.keys{
                                    ui.label(&row.key);ui.label(row.installed.as_deref().unwrap_or("Unassigned"));
                                    ui.label(row.proposed.as_deref().unwrap_or("Unassigned"));ui.label(&row.change);ui.end_row();
                                }
                            });
                        });
                        profile_details_ui(ui,&r.details);
                    });
                });
            }
            if images.len()==1 {if ui.checkbox(&mut self.make_active,"Make this profile active after verified installation").changed(){self.sync_confirm=false;}}
            else{self.make_active=false;}
            ui.add_enabled(capacity_ok,egui::Checkbox::new(&mut self.sync_confirm,"I reviewed these exact changes and approve writing them to PicoRem."));
            if ui.add_enabled(capacity_ok && self.sync_confirm,egui::Button::new("Install & verify").fill(iris_fill(self.dark))).clicked(){
                let active=self.make_active;let directory=(*directory).clone();self.reviewed=None;
                self.run(move|c|{let msg=device::install_reviewed(c,&images,&directory,active)?;Ok(mutation(c,msg))});
            }
        });
        if !idle {
            ui.spinner();
            ui.label("Communicating with PicoRem. Keep the remote connected.");
        }
    }
    fn hid_host_fields(&mut self, ui: &mut egui::Ui, salt: &'static str) {
        let local = ble_hid::hosts(std::iter::once(&self.project)
            .chain(self.ws.contexts.iter().map(|c| &c.project)));
        let mut hosts = self.hid_hosts.clone();
        for h in local {
            if !hosts.iter().any(|x| x.key() == h.key()) { hosts.push(h); }
        }
        for m in &self.cat.models {
            if m.source != ble_hid::SOURCE { continue; }
            if let (Some(peer), Some(ty)) = (m.original["peer"].as_str(), m.original["address_type"].as_u64()) {
                if ty <= 3 {
                    if let Ok(h) = ble_hid::Host::new(peer, ty as u8, &m.model) {
                        if !hosts.iter().any(|x| x.key() == h.key()) { hosts.push(h); }
                    }
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Known host");
            egui::ComboBox::from_id_salt((salt, "host"))
                .selected_text(if self.hid_peer.is_empty() { "Choose or enter below" } else { &self.hid_peer })
                .show_ui(ui, |ui| {
                    for h in hosts {
                        let label = format!("{} · {} · {}", h.name, h.peer, ble_hid::ADDRESS_TYPES[h.address_type as usize]);
                        if ui.selectable_label(self.hid_peer == h.peer && self.hid_type == h.address_type, label).clicked() {
                            self.hid_peer = h.peer;
                            self.hid_type = h.address_type;
                            self.hid_model = h.name;
                        }
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Saved identity address");
            ui.add(egui::TextEdit::singleline(&mut self.hid_peer).hint_text("AA:BB:CC:DD:EE:FF").desired_width(160.));
            egui::ComboBox::from_id_salt((salt, "type"))
                .selected_text(ble_hid::ADDRESS_TYPES[self.hid_type as usize])
                .show_ui(ui, |ui| {
                    for (n, label) in ble_hid::ADDRESS_TYPES.iter().enumerate() {
                        ui.selectable_value(&mut self.hid_type, n as u8, *label);
                    }
                });
        });
    }
    fn open_hid_catalog(&mut self, index: usize) {
        self.set_library_scope(LibraryScope::Bluetooth);
        self.query.clear();
        self.db_category.clear();
        self.db_brand.clear();
        self.db_source.clear();
        if self.db_active { self.refresh_db(); }
        // Select the saved host immediately. A background indexed search
        // never replaces this selection; only an explicit code-set click can.
        self.select_model(index);
        self.library_tool = None;
    }
    fn hid_catalog_ui(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("BLE HID devices").default_open(true).show(ui, |ui| {
            ui.label("Pair on PicoRem first, then use Create HID remote on the remote. Recover its identity here, or enter a known saved identity manually.");
            ui.weak("Profiles reveal stored host addresses, not live pairing or connection state. Generic HID support depends on the host.");
            ui.horizontal_wrapped(|ui| {
                let endpoint_ready = if self.wifi { !self.ip.is_empty() && !self.key.is_empty() } else { !self.port.is_empty() };
                if ui.add_enabled(endpoint_ready && self.worker.is_none(), egui::Button::new("Read HID hosts from PicoRem")).clicked() {
                    self.hid_hosts.clear();
                    self.hid_read_message = "Read requested; see connection status below.".into();
                    self.run(|c| recovery::read(c, None).map(Worker::HidHosts));
                }
                ui.label(&self.hid_read_message);
                let count = self.cat.models.iter().filter(|m| m.source == ble_hid::SOURCE).count();
                if ui.add_enabled(count > 0 && self.catalog_backup_idle(), egui::Button::new(format!("Browse HID catalog ({count})"))).clicked() {
                    if let Some(i) = self.cat.models.iter().position(|m| m.source == ble_hid::SOURCE) {
                        self.open_hid_catalog(i);
                    }
                }
            });
            self.hid_host_fields(ui, "catalog-hid");
            ui.horizontal_wrapped(|ui| {
                ui.label("Manufacturer");
                ui.text_edit_singleline(&mut self.hid_brand);
                ui.label("Model");
                ui.text_edit_singleline(&mut self.hid_model);
            });
            let host = ble_hid::Host::new(&self.hid_peer, self.hid_type, &self.hid_model);
            let ready = self.catalog_backup_idle() && self.catalog_error.is_none() && self.restore_error.is_none();
            if ui.add_enabled(ready && host.is_ok(), egui::Button::new("Save / open HID device")).clicked() {
                let result = host.and_then(|h| {
                    if let Some(i) = self.cat.models.iter().position(|m| m.source == ble_hid::SOURCE && m.path == h.path()) {
                        return Ok(i);
                    }
                    let model = ble_hid::model(&h, &self.hid_brand, &self.hid_model)?;
                    let mut models = self.cat.models.clone();
                    let index = models.len();
                    models.push(model);
                    self.commit_catalog(models)?;
                    Ok(index)
                });
                if let Some(i) = self.report(result) {
                    self.open_hid_catalog(i);
                    self.status = "HID catalog ready. Select commands, preview a new profile, or add checked commands to the current profile.".into();
                }
            }
        });
    }
    fn hid_command_editor(&mut self, ui: &mut egui::Ui) {
        self.hid_host_fields(ui, "editor-hid");
        ui.label("HID mapping");
        egui::ComboBox::from_id_salt("hid-report-preset")
            .selected_text(ble_hid::PRESETS.get(self.hid_preset).map(|p| p.0).unwrap_or("Custom report"))
            .show_ui(ui, |ui| {
                for (n, &(name, selector, usage)) in ble_hid::PRESETS.iter().enumerate() {
                    ui.selectable_value(&mut self.hid_preset, n, format!("{name} · {} 0x{usage:04X}", if selector == 0 { "Keyboard" } else { "Consumer" }));
                }
                ui.selectable_value(&mut self.hid_preset, ble_hid::PRESETS.len(), "Custom report");
            });
        let custom = self.hid_preset == ble_hid::PRESETS.len();
        if custom {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.hid_selector, 0, "Keyboard (8 bytes)");
                ui.selectable_value(&mut self.hid_selector, 1, "Consumer (2 bytes LE)");
            });
            ui.add(egui::TextEdit::singleline(&mut self.hid_hex).hint_text(if self.hid_selector == 0 { "0000520000000000" } else { "CD00" }));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Custom command label (optional for preset)");
            ui.text_edit_singleline(&mut self.hid_label);
        });
        let host = ble_hid::Host::new(&self.hid_peer, self.hid_type, &self.hid_model);
        let command = host.as_ref().map_err(|e| e.clone()).and_then(|h| {
            let mut v = if custom {
                serde_json::json!({"id":uuid::Uuid::new_v4().to_string(),"name":self.hid_label.trim(),
                    "kind":"hid","peer":h.peer,"address_type":h.address_type,"report_id":self.hid_selector,"data_hex":self.hid_hex})
            } else { ble_hid::preset(h, self.hid_preset)? };
            if !self.hid_label.trim().is_empty() { v["name"] = serde_json::json!(self.hid_label.trim()); }
            interop::validate_command(&v)?;
            Ok(v)
        });
        if let Err(e) = &command { ui.weak(e); }
        let ready = command.is_ok() && self.ws.selected.is_some() && self.readable_local();
        if ui.add_enabled(ready, egui::Button::new("Add HID mapping to current profile")).clicked() {
            let result = command.clone().and_then(|v| {
                let (kind, b) = encode(&v)?;
                let mut project = self.project.clone();
                workspace::append_command(&mut project, v["name"].as_str().unwrap_or("HID command"), kind, &b)?;
                self.apply_command_change(project, "HID command added. Assign it manually or select Suggest layout.".into())
            });
            self.report(result);
        }
        let existing = host.ok().and_then(|h| self.cat.models.iter().position(|m| m.source == ble_hid::SOURCE && m.path == h.path()));
        if ui.add_enabled(command.is_ok() && existing.is_some() && self.catalog_backup_idle(), egui::Button::new("Save mapping to known host catalog")).clicked() {
            if let (Some(index), Ok(mut v)) = (existing, command) {
                let result = (|| {
                    let mut next = self.cat.models.clone();
                    let bytes = encode(&v)?;
                    if !next[index].commands.iter().any(|c| encode(c).ok() == Some(bytes.clone()) && c["name"] == v["name"]) {
                        v["id"] = serde_json::json!(uuid::Uuid::new_v4().to_string());
                        if next[index].commands.len() >= 4096 { return Err("Host catalog has 4096 mappings; remove unused mappings before adding more".into()); }
                        next[index].commands.push(v);
                        self.commit_catalog(next)?;
                    }
                    if self.model == Some(index) { self.select_model(index); }
                    Ok(())
                })();
                if self.report(result).is_some() { self.status = "HID mapping saved in native catalog.".into(); }
            }
        }
        ui.weak("Pair and test HID on PicoRem after Review & Sync. Direct HID transmission is not exposed through Studio's USB/Wi-Fi management interface.");
    }
    fn wireless_editor(&mut self, ui: &mut egui::Ui, diagnostics: bool) {
        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui
                .selectable_value(&mut self.route_kind, 0, "Wi-Fi / UDP")
                .changed();
            changed |= ui
                .selectable_value(&mut self.route_kind, 1, "Bluetooth LE / GATT")
                .changed();
            changed |= ui.selectable_value(&mut self.route_kind, 2, "Bluetooth LE / HID").changed();
            changed |= ui.selectable_value(&mut self.route_kind, 3, "MQTT").changed();
        });
        if changed { self.route_confirm = false; self.mqtt_ui.reset_test_approval(); }
        if self.route_kind == 3 {
            self.mqtt_mapping_ui(ui);
            return;
        }
        if self.route_kind == 2 {
            self.hid_command_editor(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Command name");
            changed |= ui.text_edit_singleline(&mut self.route_name).changed();
        });
        if self.route_kind == 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("IPv4 host");
                changed |= ui.text_edit_singleline(&mut self.route_host).changed();
                ui.label("UDP port");
                changed |= ui
                    .add(egui::DragValue::new(&mut self.route_port).range(1..=65535))
                    .changed();
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Known BLE address");
                changed |= ui.text_edit_singleline(&mut self.route_peer).changed();
                ui.label("Address type");
                egui::ComboBox::from_id_salt("ble-type")
                    .selected_text(
                        ["Public", "Random", "Public identity", "Random identity"]
                            [self.route_type as usize],
                    )
                    .show_ui(ui, |ui| {
                        for (i, n) in ["Public", "Random", "Public identity", "Random identity"]
                            .iter()
                            .enumerate()
                        {
                            changed |= ui
                                .selectable_value(&mut self.route_type, i as u8, *n)
                                .changed();
                        }
                    });
                ui.label("Characteristic handle");
                changed |= ui
                    .add(egui::DragValue::new(&mut self.route_handle).range(1..=65535))
                    .changed();
            });
        }
        ui.label("Hex payload");
        changed |= ui.text_edit_singleline(&mut self.route_hex).changed();
        if changed {
            self.route_confirm = false;
        }
        let v = if self.route_kind == 0 {
            serde_json::json!({"kind":"udp","host":self.route_host,"port":self.route_port,"data_hex":self.route_hex})
        } else {
            serde_json::json!({"kind":"ble","peer":self.route_peer,"address_type":self.route_type,"handle":self.route_handle,"data_hex":self.route_hex})
        };
        let encoded = encode(&v);
        if ui
            .add_enabled(
                self.ws.selected.is_some() && !self.route_name.trim().is_empty() && encoded.is_ok(),
                egui::Button::new("Add command to selected configuration"),
            )
            .clicked()
        {
            if let Ok((kind, data)) = encoded.clone() {
                let result =
                    workspace::append_command(&mut self.project, &self.route_name, kind, &data);
                if self.report(result).is_some() {
                    self.status = "Wireless command added locally; assign it in Designer.".into();
                    self.reviewed = None;
                }
            }
        }
        if diagnostics {
            ui.label("Test only documented payloads and a device you control. UDP test joins the entered Wi-Fi network and may save it; GATT test uses a known public/random peer and disconnects afterwards.");
            ui.checkbox(
                &mut self.route_confirm,
                "Approve sending this one diagnostic command and, for UDP, the Wi-Fi join",
            );
            if ui
                .add_enabled(
                    self.route_confirm && !self.wifi && self.worker.is_none() && encoded.is_ok(),
                    egui::Button::new("Send one diagnostic command"),
                )
                .clicked()
            {
                if let Ok((kind, data)) = encoded {
                    let ssid = self.ssid.clone();
                    let password = std::mem::take(&mut self.password);
                    self.run(move |c| {
                        let msg = if kind == 1 {
                            wireless::test_udp(c, ssid.as_bytes(), password.as_bytes(), &data)
                        } else {
                            wireless::send_route(c, kind, &data)
                        }?;
                        Ok(Worker::BridgeReport(msg))
                    });
                }
            }
        }
    }
    fn advanced(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.add(ui_skin::button(ui, "settings", "Catalog diagnostics…")).clicked() {
                self.tab=4;self.library_tool=Some(LibraryTool::Diagnostics);
            }
            if ui.add(ui_skin::button(ui, "folder", "IR staging…")).clicked() {
                self.tab=4;self.library_tool=Some(LibraryTool::Staging);
            }
        });

        ui.collapsing("Add wireless command", |ui| self.wireless_editor(ui, false));
        ui.horizontal_wrapped(|ui| {

            if ui.button("New").clicked() {
                self.reset(Project::default());
                self.status = "New layout. Load or create a command base before export.".into()
            }
            if ui.button("Layout sample").clicked() {
                let result = self.load(include_bytes!("../examples/Graphite-Iris-layout.json"));
                if self.report(result).is_some() {
                    self.status = "Layout sample only — no command base, no transfer.".into();
                }
            }
            if ui.button("Open…").clicked() {
                if let Some(p) = file_open(
                    "Studio project or PicoRem profile",
                    &["json", "pdp", "pdp2", "pdp3", "pdp4", "bin"],
                ) {
                    let r = bounded(&p, 8 * 1024 * 1024).and_then(|b| self.load(&b));
                    if self.report(r).is_some() {
                        if p.extension().is_some_and(|x| x == "json") {
                            self.path = Some(p);
                        }
                        self.status = "Project loaded".into();
                    }
                }
            }
            if ui.button("Attach command base…").clicked() {
                if let Some(path)=file_open("PDP2 / PDP3 command base",&["pdp","pdp2","pdp3","bin"]){
                    let result=bounded(&path,layout::MAX as u64).and_then(|b|layout::promote(&b));
                    if let Some(base)=self.report(result) {
                        self.project.base=base;
                        let _=self.project.fork_identity();
                        for p in &mut self.project.pages{for w in &mut p.widgets{if w.kind==1{w.action=65535;}if w.kind==10{w.gesture=[255;6];}}}
                        self.status="Command base attached with new identity; reassign every touch command and gesture.".into();
                    }
                }
            }
            if ui.button("Save project…").clicked() {
                if let Some(p) = file_save("remote.picorem.json", "json") {
                    let r = serde_json::to_vec_pretty(&self.project)
                        .map_err(|e| e.to_string())
                        .and_then(|b| write_new(&p, &b));
                    if self.report(r).is_some() {
                        self.path = Some(p);
                        self.status = "Editable project saved".into();
                    }
                }
            }
            if ui.button("Export PDP4…").clicked() {
                let compiled = self.project.compile();
                if let Some(b) = self.report(compiled) {
                    if let Some(p) = file_save("remote.pdp4", "pdp4") {
                        let r = write_new(&p, &b);
                        if self.report(r).is_some() {
                            self.status = format!(
                                "Exported {} bytes · CRC {:08X}",
                                b.len(),
                                crc32fast::hash(&b)
                            )
                        }
                    }
                }
            }
        });
    }
    fn add_widget(&mut self, kind: u8) {
        let mut w = Widget::new(kind, 0, 0);
        // Prefer the full-width touchpad when a page has space. Do not resize existing pads.
        if kind == 10 {
            let mut wide = w.clone();
            wide.w = 30;
            wide.h = 20;
            if (0..=33 - wide.h).any(|y| {
                wide.y = y;
                self.project.valid_geometry(self.page, &wide, None)
            }) {
                w.w = wide.w;
                w.h = wide.h;
            }
        }
        if kind == 1 {
            w.action = 65535;
        }
        if kind == 2 && self.project.pages.len() > 1 {
            w.action = ((self.page + 1) % self.project.pages.len()) as u16;
        }
        if self.project.pages[self.page].widgets.len() >= 32
            || self
                .project
                .pages
                .iter()
                .map(|p| p.widgets.len())
                .sum::<usize>()
                >= 128
        {
            self.status = "Widget limit reached".into();
            return;
        }
        for y in 0..=33 - w.h {
            for x in 0..=30 - w.w {
                w.x = x;
                w.y = y;
                if self.project.valid_geometry(self.page, &w, None) {
                    let page = &mut self.project.pages[self.page];
                    page.widgets.push(w);
                    let idx = page.widgets.len() - 1;
                    self.select_widget(Some(idx), false);
                    return;
                }
            }
        }
        self.status = "No free grid space for that widget".into();
    }
    fn clear_designer_selection(&mut self) {
        self.selected = None;
        self.multi.clear();
        self.group_drag = None;
        self.drag = None;
        self.preview_contact = None;
        self.preview_footer = None;
        self.preview_all = false;
        self.assign_query.clear();
    }
    fn select_widget(&mut self, idx: Option<usize>, toggle: bool) {
        self.key_selected = None;
        if !toggle {
            self.multi.clear();
        }
        if let Some(i) = idx {
            if toggle && self.multi.contains(&i) {
                self.multi.remove(&i);
            } else {
                self.multi.insert(i);
            }
        }
        self.selected = idx
            .filter(|i| self.multi.contains(i))
            .or_else(|| self.multi.iter().next_back().copied());
        self.assign_query.clear();
    }
    fn designer_actions(&mut self, ui: &mut egui::Ui) {
        let mut undo = false;
        let mut redo = false;
        let mut copy = false;
        let mut paste = false;
        let mut duplicate = false;
        let mut delete = false;
        let mut all = false;
        let mut nudge = (0, 0);
        let mut arrange = None;
        if !self.preview
            && !ui.ctx().wants_keyboard_input()
            && self.template_preview.is_none()
            && self.hybrid_preview.is_none()
            && !self.command_manager_open
            && !self.sim_open
        {
            ui.input_mut(|i| {
                redo = i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y);
                undo = !redo && i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z);
                copy = i.consume_key(egui::Modifiers::COMMAND, egui::Key::C);
                paste = i.consume_key(egui::Modifiers::COMMAND, egui::Key::V);
                duplicate = i.consume_key(egui::Modifiers::COMMAND, egui::Key::D);
                all = i.consume_key(egui::Modifiers::COMMAND, egui::Key::A);
                delete = i.consume_key(egui::Modifiers::NONE, egui::Key::Delete);
                for (k, d) in [
                    (egui::Key::ArrowLeft, (-1, 0)),
                    (egui::Key::ArrowRight, (1, 0)),
                    (egui::Key::ArrowUp, (0, -1)),
                    (egui::Key::ArrowDown, (0, 1)),
                ] {
                    if i.consume_key(egui::Modifiers::NONE, k) {
                        nudge = d;
                    }
                }
            });
        }
        let count = self.multi.len();
        ui.add_enabled_ui(!self.preview, |ui| {
            ui.horizontal_wrapped(|ui| {
                undo |= ui
                    .add_enabled(
                        self.designer_history.can_undo(),
                        ui_skin::button(ui, "back", "Undo"),
                    )
                    .on_hover_text("Ctrl+Z")
                    .clicked();
                redo |= ui
                    .add_enabled(
                        self.designer_history.can_redo(),
                        ui_skin::button(ui, "right", "Redo"),
                    )
                    .on_hover_text("Ctrl+Y")
                    .clicked();
                ui.separator();
                copy |= ui
                    .add_enabled(count > 0, ui_skin::button(ui, "folder", "Copy"))
                    .on_hover_text("Ctrl+C · same profile")
                    .clicked();
                paste |= ui
                    .add_enabled(
                        self.designer_clipboard.is_some(),
                        ui_skin::button(ui, "download", "Paste"),
                    )
                    .on_hover_text("Ctrl+V · keep relative positions")
                    .clicked();
                duplicate |= ui
                    .add_enabled(count > 0, ui_skin::button(ui, "grid", "Duplicate"))
                    .on_hover_text("Ctrl+D")
                    .clicked();
                delete |= ui
                    .add_enabled(count > 0, ui_skin::button(ui, "trash", "Delete"))
                    .on_hover_text("Delete selected widgets (undoable)")
                    .clicked();
                if count >= 2 {
                    ui.menu_button("Arrange", |ui| {
                        use designer_tools::Arrange::*;
                        for (caption, op) in [
                            ("Align left", Left), ("Align horizontal centers", HCenter), ("Align right", Right),
                            ("Align top", Top), ("Align vertical centers", VCenter), ("Align bottom", Bottom),
                            ("Equal horizontal gaps", SpaceHorizontal), ("Equal vertical gaps", SpaceVertical),
                            ("Match selected widget width", Width), ("Match selected widget height", Height),
                        ] {
                            let enabled = count >= 3 || !matches!(op, SpaceHorizontal | SpaceVertical);
                            if ui.add_enabled(enabled, egui::Button::new(caption)).clicked() {
                                arrange = Some(op);
                                ui.close_menu();
                            }
                        }
                    });
                }
                ui.menu_button("Page templates", |ui| {
                    for (kind, title) in ["Numeric keypad", "Navigation buttons", "Swipe touchpad"]
                        .into_iter()
                        .enumerate()
                    {
                        if ui.button(title).clicked() {
                            let r = designer_tools::preset(&self.project, self.page, kind as u8);
                            if let Some((next, missing)) = self.report(r) {
                                self.queue_template(next, title.into(), missing);
                            }
                            ui.close_menu();
                        }
                    }
                    ui.separator();
                    if ui.button("Save current page…").clicked() {
                        if let Some(path) = file_save("page.picorem-template.json", "json") {
                            let r = designer_tools::Template::capture(&self.project, self.page)
                                .and_then(|t| {
                                    serde_json::to_vec_pretty(&t).map_err(|e| e.to_string())
                                })
                                .and_then(|b| write_new(&path, &b));
                            if self.report(r).is_some() {
                                self.status = "Reusable page template saved.".into();
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Open page template…").clicked() {
                        if let Some(path) = file_open("PicoRem page template", &["json"]) {
                            let r = bounded(&path, 1024 * 1024)
                                .and_then(|b| designer_tools::Template::decode(&b))
                                .and_then(|t| {
                                    Ok((t.apply(&self.project, self.page)?, t.page.name))
                                });
                            if let Some((next, title)) = self.report(r) {
                                self.queue_template(next, title, vec![]);
                            }
                        }
                        ui.close_menu();
                    }
                });
                ui.weak(format!("{count} selected"));
            })
        });
        if self.preview {
            return;
        }
        if undo && self.designer_history.undo(&mut self.project)
            || redo && self.designer_history.redo(&mut self.project)
        {
            self.page = self.page.min(self.project.pages.len() - 1);
            self.clear_designer_selection();
            self.key_selected = None;
            self.template_preview = None;
            self.status = "Designer history restored.".into();
            return;
        }
        if all {
            self.multi = (0..self.project.pages[self.page].widgets.len()).collect();
            self.selected = self.multi.iter().next_back().copied();
            self.key_selected = None;
        }
        let owner = self.ws.selected.clone().unwrap_or_default();
        if copy {
            let r = designer_tools::Clipboard::copy(&owner, &self.project, self.page, &self.multi);
            if let Some(c) = self.report(r) {
                self.status = format!("Copied {} widgets", c.count());
                self.designer_clipboard = Some(c);
            }
        }
        if duplicate || paste {
            let r = if duplicate {
                designer_tools::selection(&self.project, self.page, &self.multi).and_then(|pairs| {
                    designer_tools::insert_group(
                        &mut self.project,
                        self.page,
                        &pairs.into_iter().map(|(_, w)| w).collect::<Vec<_>>(),
                    )
                })
            } else {
                self.designer_clipboard
                    .as_ref()
                    .ok_or_else(|| "Clipboard is empty".to_owned())
                    .and_then(|c| c.paste(&owner, &mut self.project, self.page))
            };
            if let Some(ids) = self.report(r) {
                self.multi = ids;
                self.selected = self.multi.iter().next_back().copied();
                self.key_selected = None;
                self.status = format!("Placed {} widgets", self.multi.len());
            }
        }
        if delete {
            let r = designer_tools::remove_group(&mut self.project, self.page, &self.multi);
            if self.report(r).is_some() {
                self.clear_designer_selection();
                self.status = "Removed selected widgets (Undo to restore).".into();
            }
        }
        if let Some(op) = arrange {
            let r = designer_tools::arrange(&mut self.project, self.page, &self.multi, self.selected, op);
            if self.report(r).is_some() { self.status = "Selection arranged on the grid. Undo to restore.".into(); }
        }
        if nudge != (0, 0) && !self.multi.is_empty() {
            let r = designer_tools::selection(&self.project, self.page, &self.multi).and_then(
                |pairs| {
                    designer_tools::move_group(
                        &mut self.project,
                        self.page,
                        &pairs,
                        nudge.0,
                        nudge.1,
                    )
                },
            );
            self.report(r);
        }
        ui.weak("Ctrl+click to select several · drag as a group · arrow keys to nudge");
    }
    fn queue_template(&mut self, next: Project, title: String, missing: Vec<String>) {
        self.template_preview = Some(TemplatePreview {
            owner: self.ws.selected.clone(),
            page: self.page,
            original: self.project.clone(),
            next,
            title,
            missing,
        });
    }
    fn designer_template_window(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.template_preview.as_ref() else {
            return;
        };
        let stale = plan.owner != self.ws.selected
            || plan.page != self.page
            || plan.original != self.project
            || self.preview;
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Review page template").collapsible(false).open(&mut open).default_width(440.).show(ctx,|ui|{
            ui.heading(&plan.title);
            ui.label(format!("Replace {} existing widgets with {} template widgets on '{}'. Other pages and physical key mappings remain unchanged.",plan.original.pages[plan.page].widgets.len(),plan.next.pages[plan.page].widgets.len(),plan.original.pages[plan.page].name));
            if !plan.missing.is_empty(){ui.colored_label(IRIS,format!("Not included (no assigned command): {}",plan.missing.join(", ")));}
            ui.weak("Review the target profile's command assignments. Imported templates bind unique matching command names; they do not copy IR signals.");
            let info=layout::base_info(&plan.next.base).ok();
            egui::ScrollArea::vertical().max_height(230.).show(ui,|ui|{
                for w in &plan.next.pages[plan.page].widgets {
                    let binding=match w.kind {
                        1=>info.as_ref().and_then(|i|i.names.get(w.action as usize)).cloned().unwrap_or("Unassigned".into()),
                        2=>plan.next.pages.get(w.action as usize).map(|p|p.name.clone()).unwrap_or("Invalid page".into()),
                        10=>w.gesture.iter().zip(["Up","Down","Left","Right","Tap","Hold"]).filter_map(|(&a,g)|info.as_ref().and_then(|i|i.names.get(a as usize)).map(|n|format!("{g}: {n}"))).collect::<Vec<_>>().join(" · "),
                        _=>TYPES[(w.kind-1) as usize].into(),
                    };
                    ui.label(format!("{}  —  {}",w.label,binding));
                }
            });
            if stale {ui.colored_label(IRIS,"The layout changed. Cancel and reopen the template.");}
            ui.horizontal(|ui|{apply=ui.add_enabled(!stale,egui::Button::new("Replace page layout")).clicked();cancel=ui.button("Cancel").clicked();});
        });
        if apply {
            let plan = self.template_preview.take().unwrap();
            self.project = plan.next;
            self.clear_designer_selection();
            self.status = "Template applied. Undo is available.".into();
        } else if !open || cancel {
            self.template_preview = None;
        }
    }
    fn open_hybrid_preview(&mut self) {
        if self.ws.selected.is_none() || layout::base_info(&self.project.base).is_err() {
            self.status = "Select a configured profile with commands to suggest a layout.".into();
            return;
        }
        let original = self.project.clone();
        let style = hybrid_layout::Navigation::for_project(&original);
        let context = self.ws.contexts.iter().find(|c| Some(&c.id) == self.ws.selected.as_ref());
        let activity = layout::base_info(&original.base).is_ok_and(|i| i.kind == 1);
        let mut sources = Vec::new();
        if activity {
            if let Some(context) = context {
                for (n, id) in context.roles.iter().enumerate() {
                    if let Some(source) = self.ws.contexts.iter().find(|c| &c.id == id && !c.activity()) {
                        let origin = [hybrid_layout::Origin::Primary, hybrid_layout::Origin::Audio, hybrid_layout::Origin::Display][n];
                        sources.push((&source.project, origin));
                    }
                }
            }
        }
        let origins = match hybrid_layout::activity_origins(&original, &sources) {
            Ok(origins) => origins,
            Err(e) => { self.status = format!("Error: {e}"); return; }
        };
        let fill_missing = !activity;
        let result = hybrid_layout::generate(&original, style, fill_missing, &origins);
        self.template_preview = None;
        self.hybrid_preview = Some(HybridPreview {
            owner: self.ws.selected.clone(), original, origins, style, fill_missing, result,
        });
    }
    fn hybrid_preview_window(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.hybrid_preview.as_mut() else { return; };
        let stale = plan.owner != self.ws.selected || plan.original != self.project;
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Suggested layout")
            .open(&mut open).default_width(570.).vscroll(true).show(ctx, |ui| {
                ui.heading(&plan.original.name);
                ui.label("Preview a layout based on the commands already in this profile. Applying it replaces the current touchscreen pages; existing physical assignments, commands, activity sequences and icon assets are retained. Nothing is sent to PicoRem.");
                let old_style = plan.style;
                let old_fill = plan.fill_missing;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut plan.style, hybrid_layout::Navigation::Buttons, "Directional buttons");
                    ui.selectable_value(&mut plan.style, hybrid_layout::Navigation::Gesture, "Gesture touchpad");
                });
                if layout::base_info(&plan.original.base).is_ok_and(|i| i.kind == 0) {
                    ui.checkbox(&mut plan.fill_missing, "Automatically fill unassigned physical keys");
                }
                if old_style != plan.style || old_fill != plan.fill_missing {
                    plan.result = hybrid_layout::generate(&plan.original, plan.style, plan.fill_missing, &plan.origins);
                }
                match &plan.result {
                    Ok(next) => {
                        ui.label(format!("Current layout: {} pages  →  Suggested layout: {} pages",
                            plan.original.pages.len(), next.project.pages.len()));
                        hybrid_overview(ui, next);
                    }
                    Err(e) => { ui.colored_label(IRIS, e); }
                }
                if stale { ui.colored_label(IRIS, "Configuration changed. Cancel and reopen to regenerate."); }
                ui.horizontal(|ui| {
                    apply = ui.add_enabled(!stale && plan.result.is_ok(), ui_skin::primary(ui, "check", "Use suggested layout")).clicked();
                    cancel = ui.button("Keep current layout").clicked();
                });
            });
        if apply {
            let preview = self.hybrid_preview.take().unwrap();
            if let Ok(next) = preview.result {
                // Suggestions can be opened outside the designer. Associate the
                // original snapshot with the selected profile before recording
                // the replacement so Undo works even from Devices or Activities.
                self.designer_history.enter(self.ws.selected.as_deref(), &self.project);
                self.designer_history.record(&self.project, false);
                self.project = next.project;
                self.designer_history.record(&self.project, false);
                self.page = self.project.initial as usize;
                self.clear_designer_selection();
                self.key_selected = None;
                self.reviewed = None;
                self.confirm = false;
                self.sync_confirm = false;
                self.preview = false;
                self.tab = 3;
                self.status = format!("Suggested layout applied: {}. Undo is available; review before syncing.", next.coverage.summary());
            }
        } else if cancel || !open {
            self.hybrid_preview = None;
        }
    }
    fn designer(&mut self, ui: &mut egui::Ui) {
        self.designer_history
            .enter(self.ws.selected.as_deref(), &self.project);
        let before = self.project.clone();
        if self.selected.is_none() {
            self.multi.clear();
        }
        if self.page >= self.project.pages.len() {
            self.page = 0;
            self.clear_designer_selection();
        }
        ui.horizontal_wrapped(|ui| {
            ui_skin::section(ui, "remote", "Remote Designer");
            ui.separator();
            ui.label("Profile");
            ui.add_enabled(
                !self.preview,
                egui::TextEdit::singleline(&mut self.project.name)
                    .desired_width(140.)
                    .char_limit(31),
            );
            ui.checkbox(&mut self.grid, "Grid");
            if ui.selectable_label(!self.preview, "Edit").clicked() {
                self.preview = false;
                self.clear_designer_selection();
            }
            if ui.selectable_label(self.preview, "Preview").clicked() {
                if !self.preview {
                    self.page = self.project.initial as usize;
                }
                self.preview = true;
                self.clear_designer_selection();
            }
            if ui
                .add_enabled(
                    !self.project.base.is_empty(),
                    ui_skin::button(ui, "menu", "Manage commands…"),
                )
                .clicked()
            {
                self.command_manager_open = true;
                self.command_name.clear();
                self.command_confirm = false;
            }
            if ui.add_enabled(
                !self.preview && self.ws.selected.is_some() && !self.project.base.is_empty(),
                ui_skin::button(ui, "spark", "Suggest layout…"),
            ).on_hover_text("Preview a hybrid layout without changing the current profile.").clicked() {
                self.open_hybrid_preview();
            }
            if ui
                .add(ui_skin::button(ui, "play", "Behavioral preview…"))
                .clicked()
            {
                self.sim_open = true;
                if !self.preview {
                    self.page = self.project.initial as usize;
                    self.clear_designer_selection();
                }
                self.preview = true;
            }
        });
        if self.ws.preview_wallpaper.is_some() {
            ui.checkbox(&mut self.show_preview_wall, "Show local wallpaper")
                .on_hover_text("Simulates the firmware's translucent buttons and touchpad. No remote settings are changed.");
            self.load_designer_wall(ui.ctx());
        }
        if self.ws.selected.is_none() {
            ui.label("Select a configured device or activity first.");
            if ui.button("Add device").clicked() {
                self.open_device_library();
            }
            return;
        }
        self.designer_actions(ui);
        ui.horizontal_wrapped(|ui| {
            let mut chosen = None;
            for (i, p) in self.project.pages.iter().enumerate() {
                let label = if i == self.project.initial as usize {
                    format!("{} ★", p.name)
                } else {
                    p.name.clone()
                };
                if ui.selectable_label(i == self.page, label).clicked() {
                    chosen = Some(i);
                }
            }
            if let Some(i) = chosen {
                self.page = i;
                self.clear_designer_selection();
                self.delete_page_confirm = false;
            }
            if ui
                .add_enabled(
                    !self.preview && self.project.pages.len() < 8,
                    ui_skin::button(ui, "plus", "Page"),
                )
                .clicked()
            {
                self.project.pages.push(Page {
                    name: format!("Page {}", self.project.pages.len() + 1),
                    widgets: vec![],
                });
                self.page = self.project.pages.len() - 1;
                self.clear_designer_selection();
            }
        });
        ui.add_enabled_ui(!self.preview, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Page name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.project.pages[self.page].name)
                        .desired_width(120.),
                );
                if ui
                    .add(ui_skin::button(ui, "home", "Set as initial page"))
                    .clicked()
                {
                    self.project.initial = self.page as u8;
                }
                ui.menu_button("Page actions", |ui| {
                    if ui.add_enabled(self.project.pages.len() < 8, egui::Button::new("Duplicate page")).clicked() {
                        let r = designer_tools::duplicate_page(&mut self.project, self.page);
                        if let Some(i) = self.report(r) {
                            self.page = i;
                            self.clear_designer_selection();
                            self.delete_page_confirm = false;
                        }
                        ui.close_menu();
                    }
                    for (label, to) in [("Move page earlier", self.page.checked_sub(1)),
                        ("Move page later", (self.page + 1 < self.project.pages.len()).then_some(self.page + 1))] {
                        if ui.add_enabled(to.is_some(), egui::Button::new(label)).clicked() {
                            if let Some(to) = to {
                                let r = designer_tools::reorder_page(&mut self.project, self.page, to);
                                if self.report(r).is_some() {
                                    self.page = to;
                                    self.clear_designer_selection();
                                    self.delete_page_confirm = false;
                                }
                            }
                            ui.close_menu();
                        }
                    }
                });
                if ui
                    .add_enabled(
                        self.project.pages.len() > 1,
                        ui_skin::button(ui, "trash", "Remove page…"),
                    )
                    .clicked()
                {
                    self.delete_page_confirm = true;
                }
                if self.delete_page_confirm {
                    if ui.button("Confirm remove").clicked() {
                        let old = self.page;
                        if self.project.pages.iter().enumerate().any(|(i, p)| {
                            i != old
                                && p.widgets
                                    .iter()
                                    .any(|w| w.kind == 2 && w.action as usize == old)
                        }) {
                            self.status =
                                "Remove incoming page links before deleting this page.".into();
                            self.delete_page_confirm = false;
                            return;
                        }
                        self.project.pages.remove(old);
                        for page in &mut self.project.pages {
                            for w in &mut page.widgets {
                                if w.kind == 2 {
                                    if w.action as usize == old {
                                        w.action = 0;
                                    } else if w.action as usize > old {
                                        w.action -= 1;
                                    }
                                }
                            }
                        }
                        if self.project.initial as usize == old {
                            self.project.initial = 0;
                        } else if self.project.initial as usize > old {
                            self.project.initial -= 1;
                        }
                        self.page = self.page.min(self.project.pages.len() - 1);
                        self.clear_designer_selection();
                        self.delete_page_confirm = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.delete_page_confirm = false;
                    }
                }
            })
        });
        ui.horizontal_wrapped(|ui| {
            let count = self.project.pages[self.page].widgets.len();
            match self.project.compile() {
                Ok(bytes) => {
                    ui.label(format!(
                        "Ready · {count}/32 widgets · {} / {} bytes",
                        bytes.len(),
                        layout::MAX
                    ));
                }
                Err(e) => {
                    ui.colored_label(
                        ui_skin::warning(self.dark),
                        format!("Draft · {count}/32 widgets · {e}"),
                    );
                }
            }
        });
        ui.separator();
        let width = ui.available_width();
        let height = ui.available_height().max(240.);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(195.);
                egui::ScrollArea::vertical()
                    .id_salt("designer-tools")
                    .max_height(height)
                    .show(ui, |ui| {
                        ui_skin::section(ui,"grid","Widgets");
                        ui.add_space(4.);
                        for i in 1..=10 {
                            if ui
                                .add_enabled(
                                    !self.preview,
                                    ui_skin::button(ui,["grid","right","menu","image","more","battery","wifi","play","power","remote"][i-1],TYPES[i - 1]).min_size(Vec2::new(172., 29.)),
                                )
                                .clicked()
                            {
                                self.add_widget(i as u8)
                            }
                        }
                        ui.separator();
                        if ui.add_enabled(!self.preview,ui_skin::button(ui,"upload","Import custom icon…")).clicked() {
                            if let Some(p) = file_open("Icon image", &["png", "jpg", "jpeg", "ico", "bmp", "svg"])
                            {
                                let r = if p.extension().is_some_and(|x|x.eq_ignore_ascii_case("svg")) {picorem_studio::svg_icon::import(&p)} else {layout::import_icon(&p)};
                                if let Some(icon) = self.report(r) {
                                    if let Some(idx) = self.project.icons.iter().position(|v| {
                                        v.w == icon.w
                                            && v.h == icon.h
                                            && v.mask == icon.mask
                                            && v.data == icon.data
                                    }) {
                                        self.status = format!("Existing icon reused: {}", idx + 1)
                                    } else if self.project.icons.len() < 16 {
                                        self.project.icons.push(icon);
                                        self.status = "Custom icon imported".into()
                                    } else {
                                        self.status = "16-icon limit reached".into()
                                    }
                                }
                            }
                        }
                        ui.weak("PNG / JPEG / ICO / BMP / simple SVG").on_hover_text("SVG: solid shapes and paths; no text, effects, embedded images, transforms or external references.");
                        ui.separator();
                        ui.weak("8 px grid · 40 px min. touch target");
                        ui_skin::divider(ui);
                        egui::CollapsingHeader::new("Physical keypad").default_open(true).show(ui,|ui|self.keypad(ui));
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                let scale = (height / 344.)
                    .clamp(0.65, 1.8)
                    .min(((width - 492.) / 240.).max(0.65));
                let size = Vec2::new(240. * scale, 320. * scale);
                let (outer, _) = ui.allocate_exact_size(size+Vec2::splat(14.),Sense::hover());
                ui.painter().rect_filled(outer,10.,Color32::from_rgb(10,13,19));
                ui.painter().rect_stroke(outer,10.,Stroke::new(1_f32,ui_skin::edge(self.dark)));
                let rect=outer.shrink(7.);
                let response=ui.interact(rect,ui.id().with("pdp4-canvas"),Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                self.draw_screen(&painter, rect, scale);
                self.interact_screen(ui, &response, rect, scale);
                ui.label(format!(
                    "240 × 320 · {}% · {}",
                    (scale * 100.) as u32,
                    if self.preview {
                        "simulation only"
                    } else {
                        "grid editing"
                    }
                ));
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_min_width(240.);
                egui::ScrollArea::vertical()
                    .id_salt("inspector")
                    .max_height(height)
                    .show(ui, |ui| self.inspector(ui));
            });
        });
        self.designer_template_window(ui.ctx());
        let continuous = self.group_drag.is_some()
            || ui.ctx().wants_keyboard_input()
            || ui.input(|i| i.pointer.primary_down());
        self.designer_history.record(&self.project, continuous);
        if self.project != before {
            self.reviewed = None;
            self.sync_confirm = false;
            self.confirm = false;
        }
    }
    fn load_designer_wall(&mut self, ctx: &egui::Context) {
        if !self.show_preview_wall || self.designer_wall.is_some() { return; }
        if let Some(encoded) = &self.ws.preview_wallpaper {
            use base64::Engine;
            let r = base64::engine::general_purpose::STANDARD.decode(encoded)
                .map_err(|e| e.to_string()).and_then(|b| appearance::as_rgb(&b));
            if let Some(image) = self.report(r) {
                self.designer_wall = Some(ctx.load_texture("designer-wallpaper",
                    egui::ColorImage::from_rgb([240, 320], image.as_raw()), egui::TextureOptions::NEAREST));
            } else { self.show_preview_wall = false; }
        }
    }

    fn draw_screen(&self, p: &egui::Painter, rect: Rect, s: f32) {
        let at = |x: f32, y: f32| rect.min + Vec2::new(x * s, y * s);
        p.rect_filled(rect, 0., Color32::from_rgb(16, 18, 23));
        if self.show_preview_wall {
            if let Some(t) = &self.designer_wall {
                p.image(
                    t.id(),
                    rect,
                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
        }
        p.rect_filled(Rect::from_min_max(rect.min, at(240., 24.)), 0., SURFACE);
        p.rect_filled(Rect::from_min_max(at(0., 288.), rect.max), 0., SURFACE);
        p.with_clip_rect(Rect::from_min_max(at(0., 0.), at(108., 24.)))
            .text(
                at(5., 12.),
                Align2::LEFT_CENTER,
                &self.project.name,
                FontId::proportional(11. * s),
                TEXT,
            );
        p.text(
            at(232., 12.),
            Align2::RIGHT_CENTER,
            "--%  Offline",
            FontId::proportional(10. * s),
            IRIS,
        );
        for (j, caption) in ["Home", "Prev", "Next", "All"].iter().enumerate() {
            let r = Rect::from_min_max(at(j as f32 * 60., 288.), at((j + 1) as f32 * 60., 320.));
            p.rect_stroke(r, 0., Stroke::new(1.0_f32, Color32::from_gray(65)));
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                *caption,
                FontId::proportional(13. * s),
                if (j == 1 && self.page == 0)
                    || (j == 2 && self.page + 1 == self.project.pages.len())
                {
                    Color32::GRAY
                } else {
                    TEXT
                },
            );
        }
        if self.grid && !self.preview {
            for x in 0..=30 {
                p.line_segment(
                    [at(x as f32 * 8., 24.), at(x as f32 * 8., 288.)],
                    Stroke::new(0.4_f32, Color32::from_gray(42)),
                );
            }
            for y in 0..=33 {
                p.line_segment(
                    [at(0., 24. + y as f32 * 8.), at(240., 24. + y as f32 * 8.)],
                    Stroke::new(0.4_f32, Color32::from_gray(42)),
                );
            }
        }
        let ws = &self.project.pages[self.page].widgets;
        for interactive in [false, true] {
            for (i, w) in ws
                .iter()
                .enumerate()
                .filter(|(_, w)| w.interactive() == interactive)
            {
                let r = Rect::from_min_size(
                    at(w.x as f32 * 8., 24. + w.y as f32 * 8.),
                    Vec2::new(w.w as f32 * 8. * s, w.h as f32 * 8. * s),
                );
                let p = p.with_clip_rect(r.intersect(rect));
                let fg = rgb(w.fg);
                // Firmware blends interactive fills against the screen-aligned wallpaper,
                // not against any underlying decoration. Protected chrome remains opaque.
                let fill = rgb(w.bg);
                if interactive && self.show_preview_wall && self.designer_wall.is_some() {
                    let t = self.designer_wall.as_ref().unwrap();
                    p.image(t.id(), rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)), Color32::WHITE);
                    let alpha = if w.kind == 10 { 170 } else { 187 }; // 10/15, 11/15
                    p.rect_filled(r, 0., Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), alpha));
                } else {
                    p.rect_filled(r, 0., fill);
                }
                if w.interactive() {
                    p.rect_stroke(r.shrink(s / 2.), 0., Stroke::new(s, rgb(w.edge)));
                }
                if w.kind == 5 {
                    p.line_segment(
                        [r.left_center(), r.right_center()],
                        Stroke::new(s, rgb(w.edge)),
                    );
                    continue;
                }
                let label = match w.kind {
                    6 => {
                        if w.label.is_empty() {
                            "--".to_owned()
                        } else {
                            format!("{}: --", w.label)
                        }
                    }
                    7 => {
                        if w.label.is_empty() {
                            "Offline".to_owned()
                        } else {
                            format!("{}: Offline", w.label)
                        }
                    }
                    10 if w.label.is_empty() && w.icon == 0 => "Touchpad".into(),
                    _ => w.label.clone(),
                };
                let h = [15., 19., 19., 27.][w.font.min(3) as usize] * s;
                let font = FontId::proportional([13., 17., 19., 26.][w.font.min(3) as usize] * s);
                let avail = (r.width() - 6. * s).max(0.);
                let mut fit = label.clone();
                if p.layout_no_wrap(fit.clone(), font.clone(), fg).size().x > avail {
                    while !fit.is_empty()
                        && p.layout_no_wrap(format!("{fit}…"), font.clone(), fg)
                            .size()
                            .x
                            > avail
                    {
                        fit.pop();
                    }
                    if !fit.is_empty() {
                        fit.push('…');
                    }
                }
                let text = !fit.is_empty() && r.height() >= h + 4. * s;
                let aw = (r.width() - 4. * s).max(0.);
                let ah = (r.height() - 4. * s).max(0.);
                let icon_size = |maxh: f32| {
                    let (sw, sh) = if w.icon >= 0x8000 {
                        self.project
                            .icons
                            .get((w.icon - 0x8000) as usize)
                            .map(|i| (i.w as f32, i.h as f32))
                            .unwrap_or((28., 28.))
                    } else {
                        (28., 28.)
                    };
                    let scale = s.min(aw / sw).min(maxh / sh);
                    Vec2::new(sw * scale, sh * scale)
                };
                if w.icon != 0 && text && ah >= h + 10. * s {
                    let sz = icon_size((ah - h - 4. * s).min(48. * s));
                    let top = r.center().y - (sz.y + h + 4. * s) / 2.;
                    self.draw_icon(
                        &p,
                        w.icon,
                        Rect::from_min_size(egui::pos2(r.center().x - sz.x / 2., top), sz),
                        fg,
                    );
                    p.text(
                        egui::pos2(r.center().x, top + sz.y + 4. * s + h / 2.),
                        Align2::CENTER_CENTER,
                        &fit,
                        font,
                        fg,
                    );
                } else if w.icon != 0 && (!text || w.kind == 4) {
                    let sz = icon_size(ah.min(48. * s));
                    self.draw_icon(&p, w.icon, Rect::from_center_size(r.center(), sz), fg);
                } else if text {
                    p.text(r.center(), Align2::CENTER_CENTER, &fit, font, fg);
                }
                if self
                    .preview_contact
                    .as_ref()
                    .is_some_and(|(idx, _, _)| *idx == i)
                    && self.preview
                {
                    p.rect_stroke(r.shrink(s / 2.), 0., Stroke::new(s, Color32::WHITE));
                }
                if (Some(i) == self.selected || self.multi.contains(&i)) && !self.preview {
                    p.rect_stroke(r.shrink(1.), 0., Stroke::new(2.5_f32, IRIS));
                }
            }
        }
    }
    fn draw_icon(&self, p: &egui::Painter, id: u16, r: Rect, fg: Color32) {
        paint_profile_icon(&self.project, p, id, r, fg);
    }
    fn icon_swatch(&self, ui: &mut egui::Ui, id: u16, bg: u16, fg: u16) {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(30.), Sense::hover());
        ui.painter().rect_filled(r, 3., rgb(bg));
        if id == 0 { return; }
        let (w, h) = if id >= 0x8000 {
            self.project.icons.get((id - 0x8000) as usize)
                .map(|i| (i.w as f32, i.h as f32)).unwrap_or((28., 28.))
        } else { (28., 28.) };
        let scale = 24. / w.max(h);
        let target = Rect::from_center_size(r.center(), Vec2::new(w * scale, h * scale));
        self.draw_icon(&ui.painter_at(r), id, target, rgb(fg));
    }
    fn preview_touch_command(&mut self, index: u8, label: &str, repeat: bool) {
        if repeat && layout::base_info(&self.project.base).is_ok_and(|i| i.routes.get(index as usize)==Some(&mqtt::ROUTE)) { return; }
        let name = layout::base_info(&self.project.base)
            .ok()
            .and_then(|i| i.names.get(index as usize).cloned())
            .unwrap_or_else(|| "Unassigned".into());
        let tag = format!(
            "touch:{label}{}",
            if repeat { " (repeat interval)" } else { "" }
        );
        let r = self.simulator.press(
            &self.project,
            &tag,
            index,
            true,
            simulation::HoldPolicy::default(),
        );
        if self.report(r).is_some() {
            self.simulator.release();
            self.status = format!("Preview only · {name} · no transmission");
        }
    }
    fn interact_screen(&mut self, ui: &egui::Ui, r: &egui::Response, rect: Rect, s: f32) {
        let pos = r.interact_pointer_pos().map(|p| (p - rect.min) / s);
        let hit = |p: Vec2, widgets: &[Widget]| -> Option<usize> {
            widgets
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, w)| w.interactive())
                .chain(
                    widgets
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, w)| !w.interactive()),
                )
                .find(|(_, w)| {
                    p.x >= w.x as f32 * 8.
                        && p.x < (w.x as f32 + w.w as f32) * 8.
                        && p.y >= 24. + w.y as f32 * 8.
                        && p.y < 24. + (w.y as f32 + w.h as f32) * 8.
                })
                .map(|(i, _)| i)
        };
        if self.preview {
            let (pointer, pressed, down, released) = ui.input(|i| {
                (
                    i.pointer.interact_pos().map(|p| (p - rect.min) / s),
                    i.pointer.button_pressed(egui::PointerButton::Primary),
                    i.pointer.primary_down(),
                    i.pointer.button_released(egui::PointerButton::Primary),
                )
            });
            let runtime_hit = |p: Vec2, ws: &[Widget]| hit(p, ws).filter(|&i| ws[i].interactive());
            let footer = |p: Vec2| {
                if p.y >= 288. && p.y < 320. && p.x >= 0. && p.x < 240. {
                    Some((p.x / 60.) as usize)
                } else {
                    None
                }
            };
            if pressed && r.contains_pointer() {
                self.preview_contact = None;
                self.preview_footer = None;
                if let Some(p) = pointer {
                    if let Some(i) = runtime_hit(p, &self.project.pages[self.page].widgets) {
                        self.preview_contact = Some((
                            i,
                            Instant::now(),
                            designer_tools::TouchContact::new(
                                self.project.pages[self.page].widgets[i].clone(),
                                p.x,
                                p.y,
                            ),
                        ));
                    } else {
                        self.preview_footer = footer(p);
                    }
                }
            }
            if down {
                let mut event = None;
                if let Some((idx, started, contact)) = &mut self.preview_contact {
                    let p = pointer.unwrap_or(Vec2::new(-1., -1.));
                    let p = if contact.widget.kind == 10 && pointer.is_some() {
                        Vec2::new(p.x.clamp(0., 239.), p.y.clamp(0., 319.))
                    } else { p };
                    let inside =
                        runtime_hit(p, &self.project.pages[self.page].widgets) == Some(*idx);
                    if pointer.is_none() {
                        // No coordinate sample: do not synthesize movement.
                    } else if let Some((a, repeat)) = contact.update(
                        p.x,
                        p.y,
                        started.elapsed().as_millis().min(u32::MAX as u128) as u32,
                        inside,
                    ) {
                        event = Some((a, repeat, contact.widget.label.clone()));
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(30));
                }
                if let Some((a, repeat, label)) = event {
                    self.preview_touch_command(a, &label, repeat);
                }
                if let Some(f) = self.preview_footer {
                    if pointer.and_then(footer) != Some(f) {
                        self.preview_footer = None;
                    }
                }
            }
            if released {
                if let Some((idx, started, contact)) = self.preview_contact.take() {
                    let p = pointer.unwrap_or(Vec2::new(-1., -1.));
                    let p = if contact.widget.kind == 10 && pointer.is_some() {
                        Vec2::new(p.x.clamp(0., 239.), p.y.clamp(0., 319.))
                    } else { p };
                    let inside =
                        runtime_hit(p, &self.project.pages[self.page].widgets) == Some(idx);
                    if pointer.is_none() {
                        // Lost contact: no simulated command.
                    } else if let Some(a) = contact.release(
                        p.x,
                        p.y,
                        started.elapsed().as_millis().min(u32::MAX as u128) as u32,
                        inside,
                    ) {
                        self.preview_touch_command(a, &contact.widget.label, false);
                    } else if contact.valid_release(p.x, p.y, inside) {
                        match contact.widget.kind {
                            2 if (contact.widget.action as usize) < self.project.pages.len() => {
                                self.page = contact.widget.action as usize;
                                self.preview_all = false;
                            }
                            8 => {
                                let r = self.simulator.start_activity(&self.project);
                                self.report(r);
                            }
                            9 => {
                                let r = self.simulator.stop_activity();
                                self.report(r);
                            }
                            _ => {}
                        }
                    }
                }
                if let Some(f) = self.preview_footer.take() {
                    if pointer.and_then(footer) == Some(f) {
                        match f {
                            0 => {
                                self.preview = false;
                                self.clear_designer_selection();
                            }
                            1 => {
                                self.page = self.page.saturating_sub(1);
                                self.preview_all = false;
                            }
                            2 => {
                                self.page = (self.page + 1).min(self.project.pages.len() - 1);
                                self.preview_all = false;
                            }
                            3 => self.preview_all = true,
                            _ => {}
                        }
                    }
                }
            }
            if !down && !released {
                self.preview_contact = None;
                self.preview_footer = None;
            }
            return;
        }
        if r.drag_started() || r.clicked() {
            if let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .map(|p| (p - rect.min) / s)
                .or(pos)
            {
                let idx = hit(p, &self.project.pages[self.page].widgets);
                let toggle = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
                if r.clicked() || !idx.is_some_and(|i| self.multi.contains(&i)) {
                    self.select_widget(idx, toggle && r.clicked());
                }
                if r.drag_started() && idx.is_some() {
                    if let Ok(original) =
                        designer_tools::selection(&self.project, self.page, &self.multi)
                    {
                        self.group_drag = Some(GroupDrag {
                            original,
                            origin: p,
                        });
                    }
                }
            }
        }
        if r.dragged() {
            if let Some(drag) = &self.group_drag {
                let d = (pos.unwrap_or(drag.origin) - drag.origin) / 8.;
                if designer_tools::move_group(
                    &mut self.project,
                    self.page,
                    &drag.original,
                    d.x.round() as i32,
                    d.y.round() as i32,
                )
                .is_err()
                {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                }
            }
        }
        if r.drag_stopped() {
            self.group_drag = None;
        }
    }
    fn inspector(&mut self, ui: &mut egui::Ui) {
        if self.preview {
            ui_skin::section(ui, "remote", "Preview");
            if self.preview_all {
                ui.label("All commands (offline)");
                if ui.button("Back to screen layout").clicked() {
                    self.preview_all = false;
                }
                if let Ok(info) = layout::base_info(&self.project.base) {
                    for (idx, name) in info.names.iter().enumerate() {
                        if ui.button(name).clicked() {
                            self.simulate_press(name, idx as u8, true, 0);
                        }
                    }
                }
                return;
            }
            ui.label("Screen taps and keypad presses are simulated. No device commands are sent.");
            if ui
                .add(ui_skin::button(ui, "clock", "Open event log & timing"))
                .clicked()
            {
                self.sim_open = true;
            }
            return;
        }
        ui.add_enabled_ui(self.multi.len() <= 1, |ui| {
            ui.collapsing("Command sources", |ui| {
                let choices: Vec<_> = self
                    .ws
                    .contexts
                    .iter()
                    .filter(|c| Some(&c.id) != self.ws.selected.as_ref())
                    .map(|c| (c.id.clone(), c.project.name.clone(), c.project.clone()))
                    .collect();
                egui::ComboBox::from_id_salt("command-source")
                    .selected_text(
                        choices
                            .iter()
                            .find(|(id, _, _)| Some(id) == self.source_context.as_ref())
                            .map(|(_, name, _)| name.as_str())
                            .unwrap_or("Another device"),
                    )
                    .show_ui(ui, |ui| {
                        for (id, name, _) in &choices {
                            if ui
                                .selectable_value(&mut self.source_context, Some(id.clone()), name)
                                .changed()
                            {
                                self.source_command = 0;
                            }
                        }
                    });
                if let Some((_, _, p)) = choices
                    .iter()
                    .find(|(id, _, _)| Some(id) == self.source_context.as_ref())
                {
                    if let Ok(info) = layout::base_info(&p.base) {
                        egui::ComboBox::from_id_salt("source-command")
                            .selected_text(
                                info.names
                                    .get(self.source_command)
                                    .map(String::as_str)
                                    .unwrap_or("Choose command"),
                            )
                            .show_ui(ui, |ui| {
                                for (i, name) in info.names.iter().enumerate() {
                                    if info.routes[i] != 3 {
                                        ui.selectable_value(&mut self.source_command, i, format!("{} [{}]", name, match info.routes[i] { 0=>"IR", 1=>"UDP", 2=>"GATT", 4=>"HID", 5=>"MQTT", _=>"Unknown" }));
                                    }
                                }
                            });
                        if ui
                            .add_enabled(
                                info.routes
                                    .get(self.source_command)
                                    .is_some_and(|v| *v != 3),
                                egui::Button::new("Add command to this profile"),
                            )
                            .clicked()
                        {
                            let n = self.source_command;
                            let pos = info.offsets[n];
                            let len = picorem_studio::u16le(&p.base, pos + 24) as usize;
                            let r = workspace::append_command(
                                &mut self.project,
                                &info.names[n],
                                info.routes[n],
                                &p.base[pos + 28..pos + 28 + len],
                            );
                            if let Some(idx) = self.report(r) {
                                if let Some(key) = self.key_selected {
                                    self.project.base[40 + key] = idx;
                                } else if let Some(w) = self
                                    .selected
                                    .and_then(|i| self.project.pages[self.page].widgets.get_mut(i))
                                {
                                    if w.kind == 1 {
                                        w.action = idx as u16;
                                    }
                                }
                                self.status = format!("Added command {}", info.names[n]);
                            }
                        }
                    }
                }
            })
        });

        ui_skin::section(ui, "sliders", "Inspector");
        if self.multi.len() > 1 {
            ui.label(format!("{} widgets selected", self.multi.len()));
            ui.weak("Move, copy, duplicate or delete the selection together. Click one widget to edit its individual settings.");
            ui.horizontal(|ui| {
                for (caption, (dx, dy)) in
                    [("←", (-1, 0)), ("↑", (0, -1)), ("↓", (0, 1)), ("→", (1, 0))]
                {
                    if ui.button(caption).clicked() {
                        let r = designer_tools::selection(&self.project, self.page, &self.multi)
                            .and_then(|a| {
                                designer_tools::move_group(&mut self.project, self.page, &a, dx, dy)
                            });
                        self.report(r);
                    }
                }
            });
            return;
        }
        ui.separator();
        let Some(i) = self.selected else {
            ui.label("Select a widget on the screen.");
            return;
        };
        let Some(original) = self.project.pages[self.page].widgets.get(i).cloned() else {
            self.clear_designer_selection();
            return;
        };
        let mut w = original.clone();
        ui.label(RichText::new(TYPES[(w.kind - 1) as usize]).strong());
        ui.label("Label");
        ui.add(egui::TextEdit::singleline(&mut w.label).char_limit(47));
        if w.kind == 1 {
            ui.label("Assign command");
            ui.add(
                egui::TextEdit::singleline(&mut self.assign_query).hint_text("Filter commands…"),
            );
            if let Ok(info) = layout::base_info(&self.project.base) {
                let q = self.assign_query.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("quick-assignment")
                    .max_height(116.)
                    .show(ui, |ui| {
                        for (idx, name) in info
                            .names
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| n.to_lowercase().contains(&q))
                        {
                            if ui.selectable_label(w.action == idx as u16, name).clicked() {
                                w.action = idx as u16;
                                if matches!(info.routes[idx],3 | mqtt::ROUTE) {
                                    w.repeat = false;
                                }
                                if w.label == "Command button" || w.label.is_empty() {
                                    w.label = name.clone();
                                }
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("Use command name").clicked() {
                        if let Some(n) = info.names.get(w.action as usize) {
                            w.label = n.clone();
                        }
                    }
                    if ui.add(ui_skin::button(ui, "close", "Unassign")).clicked() {
                        w.action = 65535;
                    }
                });
            }
        }
        ui.horizontal(|ui| {
            ui.label("Column");
            ui.add(egui::DragValue::new(&mut w.x).range(0..=29));
            ui.label("Row");
            ui.add(egui::DragValue::new(&mut w.y).range(0..=32));
        });
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(egui::DragValue::new(&mut w.w).range(1..=30));
            ui.label("Height");
            ui.add(egui::DragValue::new(&mut w.h).range(1..=33));
        });
        color(ui, "Fill", &mut w.bg);
        color(ui, "Text", &mut w.fg);
        color(ui, "Border", &mut w.edge);
        ui.horizontal(|ui| {
            ui.label("Font");
            ui.add(egui::DragValue::new(&mut w.font).range(0..=3));
        });
        let icons = &self.project.icons;
        let label = if w.icon <= 12 {
            ICON_NAMES[w.icon as usize]
        } else {
            icons
                .get(w.icon.saturating_sub(0x8000) as usize)
                .map(|a| a.name.as_str())
                .unwrap_or("Invalid")
        };
        ui.horizontal(|ui| {
            ui.label("Icon");
            self.icon_swatch(ui, w.icon, w.bg, w.fg);
            egui::ComboBox::from_id_salt("icon")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (i, title) in ICON_NAMES.iter().enumerate() {
                        ui.horizontal(|ui| {
                            self.icon_swatch(ui, i as u16, w.bg, w.fg);
                            ui.selectable_value(&mut w.icon, i as u16, *title);
                        });
                    }
                    if !icons.is_empty() {
                        ui.separator();
                        ui.weak("Custom icons");
                    }
                    for (i, icon) in icons.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let id = 0x8000 + i as u16;
                            self.icon_swatch(ui, id, w.bg, w.fg);
                            ui.selectable_value(&mut w.icon, id, &icon.name);
                        });
                    }
                });
        });
        let names = layout::base_info(&self.project.base)
            .map(|i| command_labels(&i))
            .unwrap_or_default();
        match w.kind {
            1 => {
                ui.label("Command");
                choose_command(ui, "action", &names, &mut w.action, true);
                let repeat_allowed = layout::base_info(&self.project.base)
                    .ok()
                    .and_then(|i| i.routes.get(w.action as usize).copied())
                    .is_some_and(|r| !matches!(r,3 | mqtt::ROUTE));
                if !repeat_allowed {
                    w.repeat = false;
                }
                ui.add_enabled(
                    repeat_allowed,
                    egui::Checkbox::new(&mut w.repeat, "Hold / repeat"),
                );
            }
            2 => {
                ui.label("Destination");
                egui::ComboBox::from_id_salt("target")
                    .selected_text(
                        self.project
                            .pages
                            .get(w.action as usize)
                            .map(|p| p.name.as_str())
                            .unwrap_or("Invalid"),
                    )
                    .show_ui(ui, |ui| {
                        for (i, p) in self.project.pages.iter().enumerate() {
                            ui.selectable_value(&mut w.action, i as u16, &p.name);
                        }
                    });
            }
            10 => {
                ui.label("Gesture commands");
                for (n, label) in [
                    "Swipe up",
                    "Swipe down",
                    "Swipe left",
                    "Swipe right",
                    "Tap",
                    "Long press",
                ]
                .iter()
                .enumerate()
                {
                    let mut a = w.gesture[n] as u16;
                    ui.label(*label);
                    choose_command(ui, *label, &names, &mut a, true);
                    w.gesture[n] = a as u8;
                }
                let repeat_allowed = layout::base_info(&self.project.base).ok().is_some_and(|info| {
                    w.gesture[..4].iter().all(|&a| a == 255 || info.routes.get(a as usize).is_some_and(|&r| !matches!(r,3 | mqtt::ROUTE)))
                });
                if !repeat_allowed { w.repeat = false; }
                ui.add_enabled(repeat_allowed, egui::Checkbox::new(&mut w.repeat, "Directional repeat"))
                    .on_hover_text("Each earned travel step emits a discrete direction command; holding still does not repeat. Sequence and MQTT commands cannot direction-repeat.");
                if w.gesture[..4].iter().any(|&a| a == 255) {
                    ui.weak("Assign all four directions for a complete navigation touchpad.");
                }
                ui.add(egui::Slider::new(&mut w.threshold, 8..=64).text("Threshold px"));
                if w.repeat {
                    ui.add(egui::Slider::new(&mut w.step, 8..=64).text("Repeat step px"));
                }
                ui.add(egui::Slider::new(&mut w.hold, 300..=1500).text("Long press ms"));
            }
            _ => {}
        }
        if w != original {
            if self.project.valid_geometry(self.page, &w, Some(i)) {
                self.project.pages[self.page].widgets[i] = w;
            } else {
                self.status = "Position rejected: protected region, minimum size or overlap".into();
            }
        }
        if ui
            .add(ui_skin::button(ui, "trash", "Delete widget"))
            .clicked()
        {
            self.project.pages[self.page].widgets.remove(i);
            self.clear_designer_selection();
        }
    }
    fn mount_harmony(&mut self, p: PathBuf) {
        let (tx, rx) = mpsc::channel();
        self.db_worker = Some(rx);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.db_cancel = Some(cancel.clone());
        std::thread::spawn(move || {
            let _ = tx.send(
                catalog_db::mount_harmony_cancelable(
                    &p,
                    &state_dir().join("catalog.sqlite3"),
                    &cancel,
                )
                .map(|n| format!("Indexed {n} Harmony devices")),
            );
        });
    }
    fn set_library_scope(&mut self, scope: LibraryScope) {
        self.library_scope = scope;
        self.library_expand_local = false;
        self.db_active = scope != LibraryScope::Local && state_dir().join("catalog.sqlite3").exists();
        self.db_brand.clear();
        self.db_category.clear();
        self.db_source.clear();
        self.db_offset = 0;
        self.db_search_generation = self.db_search_generation.wrapping_add(1);
        self.db_search_due = None;
        self.db_rows.clear();
        self.db_count = 0;
        self.db_error = None;
        self.db_family = None;
        self.model = None;
        self.chosen.clear();
        self.live_dialog = false;
        self.catalog_remove_confirm = false;
        if self.db_active { self.refresh_db(); }
    }
    fn open_device_library(&mut self) {
        self.tab = 4;
        self.set_library_scope(LibraryScope::All);
    }
    fn search_options(&self) -> discovery::Search {
        discovery::Search {
            transport: self.library_scope.transport(),
            query: self.query.clone(),
            brand: self.db_brand.clone(),
            category: self.db_category.clone(),
            source: self.db_source.clone(),
            collapse: self.db_collapse,
            related: self.db_related,
            offset: self.db_offset,
        }
    }
    fn refresh_db(&mut self) {
        self.db_query = self.query.clone();
        self.db_search_generation = self.db_search_generation.wrapping_add(1);
        self.db_search_due = Some(Instant::now() + Duration::from_millis(220));
        self.db_rows.clear();
        self.db_count = 0;
        self.db_family = None;
        self.db_error = None;
        self.model = None;
        self.chosen.clear();
        self.live_dialog = false;
    }
    fn search_busy(&self) -> bool {
        self.db_search_due.is_some() || self.db_search_worker.is_some()
    }
    fn poll_search(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.db_search_worker {
            match rx.try_recv() {
                Ok((generation, result, cached)) => {
                    self.db_search_worker = None;
                    if generation == self.db_search_generation {
                        if let Some((filters, inventory)) = cached {
                            self.db_filters = filters;
                            self.db_inventory = inventory;
                        }
                        match result {
                            Ok(page) => {
                                self.db_count = page.count;
                                self.db_rows = page.rows;
                                self.db_family = page.family;
                            }
                            Err(e) => {
                                self.db_error = Some(e);
                                self.db_count = 0;
                                self.db_rows.clear();
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.db_search_worker = None;
                    self.db_error = Some("Search worker stopped; try again.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(60))
                }
            }
        }
        if let Some(due) = self.db_search_due {
            if self.db_search_worker.is_none() && self.db_worker.is_none() {
                if Instant::now() >= due {
                    self.db_search_due = None;
                    let search = self.search_options();
                    let generation = self.db_search_generation;
                    let load_facets = self.db_inventory.is_empty() || self.db_filters.0.is_empty();
                    let db = state_dir().join("catalog.sqlite3");
                    let (tx, rx) = mpsc::channel();
                    self.db_search_worker = Some(rx);
                    std::thread::spawn(move || {
                        let result = catalog_db::discover(&db, &search);
                        let cached = if load_facets {
                            catalog_db::filters(&db)
                                .and_then(|f| catalog_db::inventory(&db).map(|i| (f, i)))
                                .ok()
                        } else {
                            None
                        };
                        let _ = tx.send((generation, result, cached));
                    });
                } else {
                    ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
    }
    fn select_model(&mut self, i: usize) {
        let m = &self.cat.models[i];
        self.model = Some(i);
        self.name = workspace::clean_name(&m.model, 31);
        self.catalog_nav = hybrid_layout::Navigation::for_device(&format!("{} {} {}", m.brand, m.model, m.category));
        self.catalog_supported = hybrid_layout::all_supported(m);
        self.chosen = self.catalog_supported.clone();
        let mut preview = CatalogHybrid::new(i, m, &self.name, &self.chosen, self.catalog_nav);
        // Prefer ALL supported commands. Only use the established budgeted
        // recommendation when the full device does not fit. Omitted choices
        // are shown explicitly and remain in the catalog for another profile.
        if preview.result.is_err() && self.chosen.iter().any(|&v| v) {
            self.chosen = studio_tools::suggested(m);
            preview = CatalogHybrid::new(i, m, &self.name, &self.chosen, self.catalog_nav);
        }
        self.catalog_hybrid = Some(preview);
        let db = state_dir().join("catalog.sqlite3");
        self.observations =
            catalog_db::observations(&db, m).unwrap_or_else(|_| vec![None; m.commands.len()]);
        self.db_alternatives = m.original["id"]
            .as_str()
            .and_then(|id| catalog_db::alternatives(&db, id).ok())
            .unwrap_or_default();
        self.command_query.clear();
        self.library_command_group.clear();
        self.live_confirm = false;
        self.live_dialog = false;
        self.live_tested = None;
        self.catalog_remove_confirm = false;
    }
    fn poll_catalog(&mut self, ctx: &egui::Context) {
        if let Some(rx)=&self.db_count_worker {
            match rx.try_recv() {
                Ok(result)=>{self.db_count_worker=None;self.db_catalog_count=Some(result);}
                Err(mpsc::TryRecvError::Disconnected)=>{self.db_count_worker=None;self.db_catalog_count=Some(Err("Catalog count worker stopped".into()));}
                Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        self.poll_search(ctx);
        if let Some(rx) = &self.coverage_worker {
            match rx.try_recv() {
                Ok(result) => {
                    self.coverage_worker = None;
                    self.db_cancel = None;
                    if let Some(report) = self.report(result) {
                        self.catalog_report = report;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.coverage_worker = None;
                    self.db_cancel = None;
                    self.status = "Coverage worker stopped".into();
                }
                Err(_) => ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        if let Some(r) = &self.db_worker {
            match r.try_recv() {
                Ok(result) => {
                    self.db_worker = None;
                    self.db_cancel = None;
                    let backup_job = self.db_backup_job.take();
                    if let Some(msg) = self.report(result) {
                        if msg.contains('\n') {
                            self.catalog_report = msg;
                            self.status =
                                "Catalog refresh finished; see report for each source.".into();
                        } else {
                            self.status = msg;
                        }
                        if backup_job != Some(false) {
                            self.db_active = self.library_scope != LibraryScope::Local && state_dir().join("catalog.sqlite3").exists();
                            self.db_offset = 0;
                            self.db_inventory.clear();
                            self.db_catalog_count=None;
                            self.db_filters = Default::default();
                            if backup_job == Some(true) {
                                self.db_brand.clear();
                                self.db_category.clear();
                                self.db_source.clear();
                                self.catalog_hybrid = None;
                                self.catalog_supported.clear();
                                self.db_alternatives.clear();
                                self.observations.clear();
                            }
                            if self.db_active { self.refresh_db(); }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.db_worker = None;
                    self.db_cancel = None;
                    self.db_backup_job = None;
                    self.status = "Catalog worker stopped".into();
                }
                Err(_) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        }
        if let Some(r) = &self.db_load {
            match r.try_recv() {
                Ok(result) => {
                    self.db_load = None;
                    if self.db_load_generation != self.db_search_generation {
                        return;
                    }
                    if let Some(m) = self.report(result) {
                        let i = if let Some(i) = self
                            .cat
                            .models
                            .iter()
                            .position(|x| x.source == m.source && x.path == m.path)
                        {
                            self.cat.models[i] = m;
                            i
                        } else {
                            self.cat.models.push(m);
                            self.cat.models.len() - 1
                        };
                        self.select_model(i);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.db_load = None;
                    self.status = "Code set worker stopped".into();
                }
                Err(_) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        }
    }
    fn library(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Device Library").size(29.).strong());
            if ui.add(ui_skin::primary(ui, "plus", "Add device")).clicked() {
                self.library_tool = Some(LibraryTool::Add);
            }
            ui.menu_button("Library tools", |ui| {
                for (label, tool) in [
                    ("Catalog settings", LibraryTool::Sources),
                    ("Learned IR library", LibraryTool::Learned),
                    ("Custom HID mappings", LibraryTool::HidMapping),
                    ("MQTT broker configuration", LibraryTool::MqttBrokers),
                    ("IR staging", LibraryTool::Staging),
                    ("Catalog diagnostics", LibraryTool::Diagnostics),
                ] {
                    if ui.button(label).clicked() {
                        self.library_tool = Some(tool);ui.close_menu();
                    }
                }
            });
        });
        if self.db_backup_job.is_some() || self.db_count_worker.is_some() {
            ui.spinner();
            ui.label("Catalog maintenance is in progress.");
            return;
        }
        let indexed = state_dir().join("catalog.sqlite3").exists();
        if let Some(error) = &self.catalog_error {
            ui.colored_label(Color32::LIGHT_RED, format!("Local catalog could not be read: {error}"));
        }
        ui.horizontal(|ui| {
            ui_skin::glyph(ui, "search", 19., ui.visuals().text_color());
            let width = (ui.available_width() - 145.).max(160.);
            let changed = ui.add(egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search manufacturer, model or command…").desired_width(width)).changed();
            if changed {
                self.library_expand_local=false;
                if self.db_active {self.db_offset=0;self.refresh_db();}
            }
            if ui.add(ui_skin::button(ui, "search", "Search")).clicked() && self.db_active {
                self.db_offset = 0;self.refresh_db();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (scope, label) in [
                (LibraryScope::All, "All devices"),
                (LibraryScope::Infrared, "Infrared"),
                (LibraryScope::Bluetooth, "Bluetooth LE"),
                (LibraryScope::Mqtt, "MQTT"),
                (LibraryScope::Local, "My library"),
            ] {
                if ui.selectable_label(self.library_scope == scope, label).clicked() && self.library_scope != scope {
                    self.set_library_scope(scope);
                }
            }
            let filter_count = (!self.db_brand.is_empty()) as usize + (!self.db_category.is_empty()) as usize
                + (!self.db_source.is_empty()) as usize + (!self.db_collapse) as usize + (!self.db_related) as usize;
            let label = if filter_count == 0 { "Filters".into() } else { format!("Filters ({filter_count})") };
            ui.menu_button(label, |ui| self.library_filters(ui));
            if self.library_scope == LibraryScope::Local && ui.add(ui_skin::button(ui, "remote", format!("Learned IR ({})", self.ws.learned.len()))).clicked() {
                self.library_tool=Some(LibraryTool::Learned);
            }
            if !self.query.is_empty() || !self.db_brand.is_empty() || !self.db_category.is_empty() || !self.db_source.is_empty() {
                if ui.button("Clear filters").clicked() {
                    self.query.clear(); self.db_brand.clear();self.db_category.clear();self.db_source.clear();
                    self.db_offset = 0;if self.db_active { self.refresh_db(); }
                }
            }
        });
        if !indexed && self.cat.models.iter().all(|m| m.source == "synthetic-demo") {
            ui.horizontal_wrapped(|ui| {
                ui.weak("No device sources yet.");
                if ui.button("Import IR file…").clicked() { self.import_catalog(); }
                if ui.button("Set up catalog sources…").clicked() { self.library_tool = Some(LibraryTool::Sources); }
                if ui.button("Restore catalog…").clicked() { self.tab = 7; }
            });
        }
        if self.db_worker.is_some() {
            ui.horizontal(|ui| {ui.spinner();ui.weak("Catalog operation running; committed data retained.");});
        }
        if let Some(cancel) = &self.db_cancel {
            if ui.button("Cancel catalog operation").clicked() {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.status = "Cancellation requested; waiting for current file/response to finish.".into();
            }
        }
        // Refresh once, including a fresh index after a completed catalog job.
        if self.db_active && (self.db_query != self.query || self.db_count == usize::MAX) {
            self.db_offset=0;self.refresh_db();
        }
        ui_skin::divider(ui);
        let list_width = (ui.available_width() * 0.34).clamp(242., 350.);
        let pane_height = ui.available_height().max(100.);
        // Independent bounded panes: list/result paging cannot push the device
        // detail and create-profile controls below the visible workspace.
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(list_width);
                ui.set_max_width(list_width);
                self.library_results(ui, pane_height);
            });
            ui.separator();
            ui.vertical(|ui| {
                let right = ui.available_width().max(200.);
                ui.set_width(right);ui.set_max_width(right);
                egui::ScrollArea::vertical().id_salt("library-detail").max_height(pane_height)
                    .auto_shrink([false, false]).show(ui, |ui| {
                        self.library_detail(ui);
                    });
            });
        });
        self.library_tool_window(ui.ctx());
        self.library_dialogs(ui);
    }

    fn library_filters(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(260.);
        ui.vertical(|ui| {
            let before = (
                self.db_brand.clone(),
                self.db_category.clone(),
                self.db_source.clone(),
                self.db_collapse,
                self.db_related,
            );
            ui.label("Manufacturer");
            ui.add(
                egui::TextEdit::singleline(&mut self.db_brand)
                    .hint_text("Any manufacturer")
                    .desired_width(150.),
            );
            let mut categories = if self.db_active { self.db_filters.0.clone() } else { vec![] };
            let mut source_ids = if self.db_active { self.db_filters.1.clone() } else { vec![] };
            for m in &self.cat.models {
                if self.library_scope.transport().accepts(&m.source, &m.category) {
                    categories.push(discovery::category(&m.category));
                    source_ids.push(m.source.clone());
                }
            }
            categories.sort();categories.dedup();
            source_ids.sort();source_ids.dedup();
            egui::ComboBox::from_id_salt("library-category")
                .selected_text(if self.db_category.is_empty() {
                    "All categories"
                } else {
                    &self.db_category
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.db_category, String::new(), "All categories");
                    for c in categories {
                        ui.selectable_value(&mut self.db_category, c.clone(), c);
                    }
                });
            egui::ComboBox::from_id_salt("library-source")
                .selected_text(if self.db_source.is_empty() {
                    "All sources".into()
                } else {
                    discovery::source_label(&self.db_source)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.db_source, String::new(), "All sources");
                    for src in source_ids {
                        ui.selectable_value(
                            &mut self.db_source,
                            src.clone(),
                            discovery::source_label(&src),
                        )
                        .on_hover_text(&src);
                    }
                });
            if self.db_active {
                ui.checkbox(&mut self.db_collapse, "Group exact duplicates");
            }
            ui.checkbox(&mut self.db_related, "Suggest related models");
            if self.db_active
                && before
                    != (
                        self.db_brand.clone(),
                        self.db_category.clone(),
                        self.db_source.clone(),
                        self.db_collapse,
                        self.db_related,
                    )
            {
                self.db_offset = 0;
                self.refresh_db();
            }
        });
    }

    fn library_results(&mut self, ui: &mut egui::Ui, pane_height: f32) {
        let options = self.search_options();
        let (mut local, local_family) = discovery::local_matches(&self.cat.models, &options);
        // The simulation-only demo remains accessible in My library, never
        // mixed with actual equipment results.
        if self.library_scope != LibraryScope::Local {
            local.retain(|&i| self.cat.models[i].source != "synthetic-demo");
        }
        // Avoid duplicating an already opened indexed hit on this page.
        // My library deliberately retains the full opened/imported collection.
        if self.db_active {
            let ids: BTreeSet<_> = self.db_rows.iter().map(|r| r.id.as_str()).collect();
            local.retain(|&i| self.cat.models[i].original["id"].as_str().is_none_or(|id| !ids.contains(id)));
        }
        if let Some(family) = local_family {
            ui.colored_label(ui_skin::warning(ui.visuals().dark_mode), format!("Related local candidates for {family}; test before using."));
        }
        if self.db_active {
            if self.search_busy() {
                ui.horizontal(|ui| { ui.spinner();ui.weak("Searching catalog…"); });
            } else if let Some(error) = &self.db_error {
                ui.colored_label(Color32::LIGHT_RED, error);
            } else if let Some(family) = &self.db_family {
                ui.colored_label(ui_skin::warning(ui.visuals().dark_mode), format!("Related candidates for {family}; test before using."));
            }
        }
        if self.db_load.is_some() {
            ui.horizontal(|ui| {ui.spinner();ui.weak("Loading commands…");});
        }
        let rows = if self.db_active { self.db_rows.clone() } else { vec![] };
        // Saved/imported matches and this indexed page share a single
        // virtualized list; paging counts refer only to the indexed catalog.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(if self.library_scope == LibraryScope::Local { "My library" } else { "Search results" }).strong());
            ui.weak(format!("{} local", local.len()));
            if self.db_active && !self.search_busy() {
                ui.weak(format!("· {} indexed", self.db_count));
            }
        });
        if self.db_active && !self.search_busy() && self.db_error.is_none() {
            ui.horizontal(|ui| {
                let first = if self.db_count==0 {0} else {self.db_offset+1};
                let last = (self.db_offset+discovery::PAGE).min(self.db_count);
                if ui.add_enabled(self.db_offset > 0, egui::Button::new("Prev")).clicked() {
                    self.db_offset = self.db_offset.saturating_sub(discovery::PAGE);self.refresh_db();
                }
                ui.weak(format!("{first}–{last}"));
                if ui.add_enabled(self.db_offset+discovery::PAGE<self.db_count, egui::Button::new("Next")).clicked() {
                    self.db_offset+=discovery::PAGE;self.refresh_db();
                }
            });
        }
        if local.is_empty() && rows.is_empty() && !self.search_busy() && self.db_load.is_none() {
            ui.weak("No matching devices. Try another search or clear filters.");
            if self.library_scope == LibraryScope::Mqtt || self.library_scope == LibraryScope::All {
                if ui.add(ui_skin::button(ui, "wifi", "Add MQTT device…")).clicked() {
                    self.mqtt_ui.new_device();self.library_tool=Some(LibraryTool::Mqtt);
                }
            }
            if self.library_scope == LibraryScope::Bluetooth || self.library_scope == LibraryScope::All {
                if ui.add(ui_skin::button(ui, "bluetooth", "Add BLE host…")).clicked() {
                    self.library_tool = Some(LibraryTool::Bluetooth);
                }
            }
        }
        // Show a short local section ahead of the indexed page. The full
        // set remains available without losing the current query/filters.
        if !rows.is_empty() && local.len() > 3 {
            let label = if self.library_expand_local { "Show fewer local".into() }
                else {format!("Show all {} local",local.len())};
            if ui.button(label).clicked() {self.library_expand_local=!self.library_expand_local;}
            if !self.library_expand_local {local.truncate(3);}
        }
        let count = local.len() + rows.len();
        let height = ui.available_height().min(pane_height).max(80.);
        let active = self.db_load.is_none() && self.db_worker.is_none();
        egui::ScrollArea::vertical().id_salt(("library-results", self.library_scope as u8))
            .max_height(height).auto_shrink([false,false]).show_rows(ui, 65., count, |ui, range| {
                for idx in range {
                    if idx < local.len() {
                        let i = local[idx];
                        let m = &self.cat.models[i];
                        let detail = format!("{} · {} commands", discovery::category(&m.category), m.commands.len());
                        let chosen = library_device_card(ui, &m.brand, &m.model, &m.category, &m.source, &detail,
                            self.model == Some(i), active);
                        if chosen { self.select_model(i); }
                    } else {
                        let r = &rows[idx-local.len()];
                        let selected = self.model.and_then(|i| self.cat.models.get(i))
                            .is_some_and(|m| m.original["id"].as_str() == Some(r.id.as_str()));
                        let detail = format!("{} · {}", discovery::category(&r.category), discovery::source_label(&r.source));
                        if library_device_card(ui, &r.brand, &r.model, &r.category, &r.source, &detail, selected, active) {
                            self.model = None;self.chosen.clear();self.live_dialog=false;
                            let id = r.id.clone();let root = self.harmony_root.clone();
                            let (tx, rx) = mpsc::channel();
                            self.db_load_generation = self.db_search_generation;self.db_load = Some(rx);
                            std::thread::spawn(move || {let _=tx.send(catalog_db::get(&state_dir().join("catalog.sqlite3"), &id, root.as_deref()));});
                        }
                    }
                }
            });
    }

    fn library_open_selected_hid_mapping(&mut self) {
        if let Some(m) = self.model.and_then(|i| self.cat.models.get(i)) {
            // Native host models retain metadata; an indexed copy has the
            // same saved identity in each HID command.
            let item = m.commands.iter().find(|c| c["kind"] == "hid").unwrap_or(&m.original);
            let peer = m.original["peer"].as_str().or_else(|| item["peer"].as_str());
            let ty = m.original["address_type"].as_u64().or_else(|| item["address_type"].as_u64());
            self.hid_peer.clear();
            self.hid_type = 0;
            if let (Some(peer), Some(ty)) = (peer, ty) {
                if let Ok(host) = ble_hid::Host::new(peer, ty.min(255) as u8, &m.model) {
                    self.hid_peer = host.peer;self.hid_type=host.address_type;
                }
            }
            self.hid_brand = m.brand.clone();self.hid_model = m.model.clone();
        }
        self.library_tool = Some(LibraryTool::HidMapping);
    }

    fn library_selected_actions(&mut self, ui: &mut egui::Ui) {
        if let Some(i) = self.model {
            ui.vertical(|ui| {
                if self.cat.models[i].source != "synthetic-demo" && !discovery::is_network_catalog(&self.cat.models[i].source,&self.cat.models[i].category)
                    && ui.button("Test selected model command…").clicked()
                {
                    ui.close_menu();
                    self.live_dialog = true;
                    self.live_index = 0;
                    self.live_confirm=false;
                    self.live_tested=None;
                }
                if ui.add_enabled(self.cat.models[i].source!="synthetic-demo" && !discovery::is_network_catalog(&self.cat.models[i].source,&self.cat.models[i].category) && self.worker.is_none(),egui::Button::new("Test next essential IR command…")).clicked(){
                    if let Some(n)=command_manager::next_test(&self.cat.models[i].commands,&self.chosen,&self.observations){
                        ui.close_menu();self.live_index=n;self.live_dialog=true;self.live_confirm=false;self.live_tested=None;
                    }else{self.status="All executable candidates have recorded observations, or no supported IR commands are available.".into();}
                }
                if ui.add_enabled(self.ws.selected.is_some(),egui::Button::new("Manage current profile commands…")).clicked(){
                    ui.close_menu();self.command_manager_open=true;self.command_name.clear();self.command_confirm=false;
                }
                if ui
                    .add_enabled(
                        self.ws.selected.is_some() && self.cat.models[i].source != "synthetic-demo",
                        egui::Button::new("Add checked commands to current profile"),
                    )
                    .clicked()
                {
                    ui.close_menu();
                    let mut p = self.project.clone();
                    let result = (|| {
                        for (j, v) in self.cat.models[i].commands.iter().enumerate() {
                            if self.chosen.get(j) == Some(&true) {
                                let (kind, b) = encode(v)?;
                                workspace::append_command(
                                    &mut p,
                                    v["name"].as_str().unwrap_or("Command"),
                                    kind,
                                    &b,
                                )?;
                            }
                        }
                        Ok(())
                    })();
                    if self.report(result).is_some() {
                        let r = self.apply_command_change(p, "Commands added. Use Suggest layout to place them automatically, or edit manually.".into());
                        if self.report(r).is_some() { self.tab = 3; }
                    }
                }
            });
        }
    }

    fn library_model_tools(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.model else { return; };
        let Some(m) = self.cat.models.get(i) else { return; };
        let count = self.chosen.iter().filter(|v| **v).count();
        let mut save_learned=false;
        let mut repair_model=false;
            if ui.add_enabled(count>0 && m.source!="synthetic-demo" && !discovery::is_network_catalog(&m.source, &m.category),egui::Button::new("Save checked to learned IR library")).clicked(){ui.close_menu();save_learned=true;}
            if ui.add_enabled(self.ws.selected.is_some() && !self.project.base.is_empty() && m.source!="synthetic-demo" && !discovery::is_network_catalog(&m.source, &m.category),egui::Button::new("Repair missing keys from this model")).on_hover_text("Use only a known model of the current equipment. Existing valid assignments are never replaced.").clicked(){ui.close_menu();repair_model=true;}
        if save_learned {
            let indices:Vec<_>=self.chosen.iter().enumerate().filter_map(|(j,b)|b.then_some(j)).collect();
            let mut next=self.ws.learned.clone();
            let r=learned::add_model(&mut next,m,&indices).and_then(|n|self.commit_learned(next,false).map(|_|n));
            if let Some(n)=self.report(r){self.status=format!("Saved {n} new learned IR records; duplicates retained once.");}
            return;
        }
        if repair_model {
            let records=m.commands.clone();let mut p=self.project.clone();
            let r=command_manager::repair(&mut p,&records).and_then(|changes|if changes.is_empty(){self.status="No unambiguous repairs found. Existing assignments preserved.".into();Ok(())}else{self.apply_command_change(p,format!("Repaired: {}",changes.join(", ")))});
            self.report(r);
            return;
        }
        let mut stage_selection=None;
            if ui.add_enabled(count>0 && self.staging_error.is_none() && !discovery::is_network_catalog(&m.source, &m.category),egui::Button::new(format!("Stage {count} selected commands"))).clicked() {
                ui.close_menu();stage_selection=Some(self.chosen.iter().enumerate().filter_map(|(j,v)|v.then_some(j)).collect::<Vec<_>>());
            }
            if ui.add_enabled(self.staging_error.is_none() && !discovery::is_network_catalog(&m.source, &m.category),egui::Button::new("Stage entire model")).on_hover_text("Includes catalog-only commands as source references, not necessarily executable.").clicked() {
                ui.close_menu();stage_selection=Some((0..m.commands.len()).collect());
            }
        if let Some(indices)=stage_selection {
            let r=interop::subset(m,&indices).and_then(|v|self.staging.add(v)).and_then(|q|self.commit_staging(q));
            if self.report(r).is_some(){self.status=format!("Staged {} commands; PC only, no remote changes.",indices.len());}
            return;
        }
    }

    fn library_model_header(&mut self, ui: &mut egui::Ui, i: usize) {
        let (brand, model, category, source) = {
            let m=&self.cat.models[i];
            (m.brand.clone(),m.model.clone(),m.category.clone(),m.source.clone())
        };
        ui.horizontal_wrapped(|ui| {
            ui_skin::icon_tile(ui, library_device_icon(&brand,&model,&category,&source), 42.);
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width()-125.).max(120.));
                let title=format!("{brand} {model}");
                ui.add(egui::Label::new(RichText::new(&title).size(21.).strong()).truncate()).on_hover_text(title);
                ui.weak(format!("{} · {}", discovery::category(&category), library_transport_label(&source,&category)));
            });
            ui.menu_button("Device actions", |ui| {
                self.library_selected_actions(ui);
                ui.separator();
                self.library_model_tools(ui);
                if ui.button("Manage local model…").clicked() {
                    self.catalog_remove_confirm=false;self.library_tool=Some(LibraryTool::LocalModel);ui.close_menu();
                }
                if discovery::is_mqtt_catalog(&source,&category) && ui.button("MQTT mappings…").clicked() {
                    self.mqtt_open_selected(i);ui.close_menu();
                }
                if discovery::is_hid_catalog(&source,&category) && ui.button("Custom HID mappings…").clicked() {
                    self.library_open_selected_hid_mapping();ui.close_menu();
                }
            });
        });
    }

    fn library_detail(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.model else {
            ui_skin::section(ui, "remote", "Choose a device");
            ui.weak("Select a search result to review commands and create a profile.");
            return;
        };
        self.library_model_header(ui, i);
        let m = &self.cat.models[i];
        if discovery::is_hid_catalog(&m.source, &m.category) {
            ui.label("Known BLE host · select keyboard and consumer mappings. Install and test on PicoRem.");
        } else if discovery::is_mqtt_catalog(&m.source,&m.category) {
            ui.label("MQTT publish mappings · configure matching broker slots on PicoRem. Select commands to generate or extend a profile.");
        } else {
            ui.label("Review recommended commands, test against your actual equipment, then create a profile.");
        }
        if m.source == "synthetic-demo" {
            ui.colored_label(
                IRIS,
                "Synthetic demonstration — cannot create a transferable profile.",
            );
        }
        ui.horizontal(|ui| {
            ui.label("Profile name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(190.));
        });
        let count = self.chosen.iter().filter(|x| **x).count();
        let supported = self.catalog_supported.iter().filter(|&&v| v).count();
        ui.horizontal_wrapped(|ui| {
            ui.label("Navigation");
            ui.selectable_value(&mut self.catalog_nav, hybrid_layout::Navigation::Buttons, "Directional buttons");
            ui.selectable_value(&mut self.catalog_nav, hybrid_layout::Navigation::Gesture, "Gesture touchpad");
        });
        if !self.catalog_hybrid.as_ref().is_some_and(|p| p.matches(i, &self.name, &self.chosen, self.catalog_nav)) {
            self.catalog_hybrid = Some(CatalogHybrid::new(i, m, &self.name, &self.chosen, self.catalog_nav));
        }
        ui.label(format!("{count} of {supported} supported commands selected · {} catalog-only", m.commands.len().saturating_sub(supported)));
        if count < supported {
            ui.colored_label(IRIS, format!("{} supported commands are not selected; they remain in the library.", supported - count));
        }
        let ready = match self.catalog_hybrid.as_ref().map(|p| &p.result) {
            Some(Ok(plan)) => {
                ui.label(plan.coverage.summary());
                ui.collapsing("Preview automatic layout", |ui| hybrid_overview(ui, plan));
                true
            }
            Some(Err(e)) => {
                if count > 0 { ui.colored_label(IRIS, e); }
                false
            }
            None => false,
        };
        if ui.add_enabled(ready, ui_skin::primary(ui, "plus", &format!("Create device profile ({count} commands)"))).clicked() {
            if let Some(Ok(plan)) = self.catalog_hybrid.as_ref().map(|p| &p.result) {
                let mut project = plan.project.clone();
                let summary = plan.coverage.summary();
                // The preview may be reused. Each committed profile
                // must nevertheless receive a distinct device identity.
                let result = project.fork_identity().map(|_| project);
                if let Some(project) = self.report(result) {
                    self.add_context(project, "Catalog device".into(), 3);
                    self.status = format!("Hybrid layout created: {summary}. Review before transfer.");
                }
            }
            return;
        }
        ui.separator();
        ui_skin::section(ui, "remote", "Commands");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.command_query).hint_text("Find command").desired_width(170.));
            let groups: BTreeSet<_> = m.commands.iter().map(|v| hybrid_layout::catalog_command_group(v["name"].as_str().unwrap_or(""))).collect();
            egui::ComboBox::from_id_salt("library-command-group")
                .selected_text(if self.library_command_group.is_empty() { "All groups" } else { &self.library_command_group })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.library_command_group, String::new(), "All groups");
                    for group in groups { ui.selectable_value(&mut self.library_command_group, group.into(), group); }
                });
        ui.menu_button("Select commands", |ui| {
            if ui.button("Recommended").clicked() {
                ui.close_menu();
                let all = self.catalog_supported.clone();
                self.chosen = if hybrid_layout::device(m, &self.name, &all, self.catalog_nav).is_ok() {
                    all
                } else {
                    studio_tools::suggested(m)
                };
            }
            if ui.button("All supported").clicked() {
                ui.close_menu();
                self.chosen = self.catalog_supported.clone();
            }
            if ui.button("Clear selection").clicked() {
                ui.close_menu();
                self.chosen.fill(false);
            }
        });
        });
        let filtered: Vec<_> = m
            .commands
            .iter()
            .enumerate()
            .filter(|(_, v)| discovery::command_matches(&self.command_query, v)
                && (self.library_command_group.is_empty()
                    || hybrid_layout::catalog_command_group(v["name"].as_str().unwrap_or("")) == self.library_command_group.as_str()))
            .map(|(n, _)| n)
            .collect();
        if filtered.is_empty() {
            ui.weak("No commands match this group or search.");
        }
        egui::ScrollArea::vertical().id_salt(("commands", i)).max_height(340.).show_rows(
            ui, 48., filtered.len(), |ui, range| {
                for n in range {
                    let j = filtered[n];
                    let v = &m.commands[j];
                    let result = encode(v);
                    let available = result.is_ok() && m.source != "synthetic-demo";
                    let name = v["name"].as_str().unwrap_or("Unnamed");
                    ui.vertical(|ui| {
                        ui.set_min_height(48.);
                        ui.horizontal(|ui| {
                            let room = (ui.available_width() - 136.).max(80.);
                            let limit = ((room / 8.).max(8.) as usize).min(48);
                            let display = library_short_text(name,limit);
                            ui.add_enabled(available, egui::Checkbox::new(&mut self.chosen[j], display)).on_hover_text(name);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add_enabled(available && v["kind"] != "hid" && v["kind"] != "mqtt", egui::Button::new("Test…"))
                                    .on_hover_text(if v["kind"] == "hid" || v["kind"] == "mqtt" { "Install and test this command on PicoRem, or use its mapping editor" } else { "Open command test" }).clicked() {
                                    self.live_index=j;self.live_dialog=true;self.live_confirm=false;self.live_tested=None;
                                }
                                if ui.button("Inspect").clicked() {self.record_details=Some(v.clone());}
                            });
                        });
                        let protocol = v["protocol"].as_str().unwrap_or(v["kind"].as_str().unwrap_or(""));
                        let observed = self.observations.get(j).and_then(|v|v.as_deref()).unwrap_or("");
                        let text = [if available {"Ready"} else {"Catalog only"}, protocol, observed]
                            .into_iter().filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" · ");
                        ui.add(egui::Label::new(RichText::new(&text).small().color(ui_skin::muted(ui.visuals().dark_mode))).truncate())
                            .on_hover_text(result.err().unwrap_or_else(||"Transferable; hardware response unverified".into()));
                    });
                }
            },
        );
        ui.collapsing("Source details",|ui|{
            ui.label(discovery::source_label(&m.source)).on_hover_text(&m.source);
            ui.label(&m.path);
            if let Some(license)=m.original["license"].as_str(){ui.weak(license);}
            if let Some(rev)=m.original["revision"].as_str(){ui.weak(format!("Revision: {rev}"));}
        });
        if !self.db_alternatives.is_empty() {
            ui.collapsing("Exact catalog alternatives", |ui| {
                for row in self.db_alternatives.clone() {
                    if ui
                        .add_enabled(
                            self.db_load.is_none(),
                            egui::Button::new(format!(
                                "{} {} · {}",
                                row.brand, row.model, row.source
                            )),
                        )
                        .clicked()
                    {
                        let root = self.harmony_root.clone();
                        let (tx, rx) = mpsc::channel();
                        self.db_load_generation = self.db_search_generation;
                        self.db_load = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send(catalog_db::get(
                                &state_dir().join("catalog.sqlite3"),
                                &row.id,
                                root.as_deref(),
                            ));
                        });
                    }
                }
            });
        }
    }

    fn library_sources_ui(&mut self, ui: &mut egui::Ui) {
        let indexed = state_dir().join("catalog.sqlite3").exists();
        if ui.add(ui_skin::button(ui, "download", "Restore a catalog…")).clicked() {
            self.tab=7;self.library_tool=None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Import IR files…").clicked() {
                self.import_catalog();
            }
            if ui.add_enabled(!self.cat.models.is_empty()&&self.db_worker.is_none()&&self.coverage_worker.is_none()&&!self.search_busy(),egui::Button::new("Index imported models")).on_hover_text("Include locally imported IR in the indexed search without replacing existing sources.").clicked(){
                let models=self.cat.models.clone();let (tx,rx)=mpsc::channel();self.db_worker=Some(rx);
                let cancel=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));self.db_cancel=Some(cancel.clone());
                std::thread::spawn(move||{let _=tx.send(catalog_db::index_imported(&state_dir().join("catalog.sqlite3"),&models,&cancel).map(|n|format!("Added {n} local models to indexed search; original files retained.")));});
            }
            if ui.button("Paste Pronto…").clicked() {
                self.pronto_open = true;
            }
            if ui.button("Import learned capture…").clicked() {
                if let Some(path) = file_open("Existing learned IR capture", &["ir"]) {
                    let result = (|| {
                        let data = bounded(&path, 2 * 1024 * 1024)?;
                        let body = std::str::from_utf8(&data).map_err(|e| e.to_string())?;
                        let mut models = sources::parse(
                            &path.to_string_lossy(),
                            body.trim_start_matches('\u{feff}'),
                            "imported learned capture",
                        )?;
                        for m in &mut models {
                            m.category = "Learned".into();
                            m.brand = "PicoRem".into();
                        }
                        let n = self.cat.add_models(models)?;
                        self.save_catalog()?;
                        Ok(n)
                    })();
                    if let Some(n) = self.report(result) {
                        if n > 0 {
                            self.set_library_scope(LibraryScope::Local);
                            self.select_model(self.cat.models.len() - 1);
                            self.library_tool = None;
                        }
                        self.status =
                            format!("Imported {n} new capture model(s), not hardware validated.");
                    }
                }
            }
            if ui
                .add_enabled(
                    self.db_worker.is_none() && self.coverage_worker.is_none() && !self.search_busy() && self.db_load.is_none(),
                    egui::Button::new("Copy Python catalog (backs up current index)…"),
                )
                .clicked()
            {
                if let Some(p) = file_open("Python SQLite catalog", &["sqlite3", "sqlite", "db"]) {
                    let dest = state_dir().join("catalog.sqlite3");
                    let (tx, rx) = mpsc::channel();
                    self.db_worker = Some(rx);
                    std::thread::spawn(move || {
                        let r = catalog_db::snapshot(&p, &dest)
                            .map(|n| format!("Copied complete catalog: {n} models"));
                        let _ = tx.send(r);
                    });
                }
            }
            if ui
                .add_enabled(
                    self.db_worker.is_none() && self.coverage_worker.is_none() && !self.search_busy() && self.db_load.is_none(),
                    egui::Button::new("Mount Harmony ZIP…"),
                )
                .clicked()
            {
                if let Some(p) = file_open("Harmony schema-2 ZIP", &["zip"]) {
                    self.mount_harmony(p);
                }
            }
            if ui
                .add_enabled(
                    self.db_worker.is_none() && self.coverage_worker.is_none() && !self.search_busy() && self.db_load.is_none(),
                    egui::Button::new("Mount Harmony folder…"),
                )
                .clicked()
            {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    self.mount_harmony(p);
                }
            }
            if ui.button("Locate moved Harmony archive…").clicked() {
                if let Some(p) = file_open("Harmony ZIP", &["zip"]) {
                    self.harmony_root = Some(p);
                }
            }
        });
        egui::CollapsingHeader::new("Index sources (online or local ZIP)").default_open(!indexed).show(ui, |ui| {
            let list = sources::source_list();
            egui::ComboBox::from_id_salt("source-key")
                .selected_text(
                    list.iter()
                        .find(|(k, _)| k == &self.source_key)
                        .map(|(_, v)| v.as_str())
                        .unwrap_or("Choose source"),
                )
                .show_ui(ui, |ui| {
                    for (k, label) in list {
                        ui.selectable_value(&mut self.source_key, k, label);
                    }
                });
            ui.checkbox(
                &mut self.source_approve,
                "Review each source’s terms before redistributing imported IR data.",
            );
            ui.horizontal_wrapped(|ui| {
                let ready = self.source_approve
                    && self.db_worker.is_none()
                    && self.coverage_worker.is_none() && !self.search_busy() && self.db_load.is_none();
                let single = ui
                    .add_enabled(ready, egui::Button::new("Download & index source"))
                    .clicked();
                let all = ui
                    .add_enabled(ready, egui::Button::new("Refresh all sources"))
                    .clicked();
                let major=ui.add_enabled(ready,egui::Button::new("Expand Harmony + IRDB")).clicked();
                if ui.add_enabled(self.db_worker.is_none()&&self.coverage_worker.is_none()&&!self.search_busy()&&self.db_load.is_none(),egui::Button::new("Index local source ZIP…")).clicked(){
                    if let Some(p)=file_open("Source ZIP for selected catalog", &["zip"]){
                        let key=self.source_key.clone();let db=state_dir().join("catalog.sqlite3");
                        let (tx,rx)=mpsc::channel();self.db_worker=Some(rx);
                        let cancel=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));self.db_cancel=Some(cancel.clone());
                        std::thread::spawn(move||{let _=tx.send(sources::import_local_archive(&p,&key,&db,&cancel));});
                    }
                }
                if single || all || major {
                    let keys = if major {vec!["harmony".into(),"irdb".into()]} else if all {
                        sources::source_list()
                            .into_iter()
                            .map(|(key, _)| key)
                            .collect::<Vec<_>>()
                    } else {
                        vec![self.source_key.clone()]
                    };
                    let (tx, rx) = mpsc::channel();
                    self.db_worker = Some(rx);
                    self.source_approve = false;
                    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    self.db_cancel = Some(cancel.clone());
                    std::thread::spawn(move || {
                        let mut reports = vec![];
                        let mut succeeded=0usize;let mut failed=0usize;
                        for key in keys {
                            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                reports
                                    .push("Cancelled; previous committed sources retained".into());
                                break;
                            }
                            match sources::refresh_cancelable(
                                &key,
                                &state_dir().join("catalog.sqlite3"),
                                &cancel,
                            ) {
                                Ok(r) => {succeeded+=1;reports.push(format!("{key}: {r}"));},
                                Err(e) => {failed+=1;reports.push(format!("{key}: FAILED — {e}"));},
                            }
                        }
                        reports.insert(0,format!("{succeeded} source(s) indexed, {failed} failed. Previously committed snapshots retained for failures."));
                        let _ = tx.send(Ok(reports.join("\n")));
                    });
                }
            });
        });
            if !self.db_inventory.is_empty(){
                ui.label("Indexed sources");
                for source in &self.db_inventory{
                    ui.horizontal_wrapped(|ui|{
                        ui.label(discovery::source_label(&source.source)).on_hover_text(&source.source);
                        ui.weak(format!("{} records · {} deferred",source.models,source.deferred));
                        let revision=source.revision.chars().take(12).collect::<String>();
                        if !revision.is_empty(){ui.weak(revision).on_hover_text(&source.revision);}
                    });
                }
            }
        
    }

    fn library_diagnostics_ui(&mut self, ui: &mut egui::Ui) {
        if !state_dir().join("catalog.sqlite3").exists() {
            ui.weak("No indexed catalog. Add catalog sources first.");return;
        }
                if ui.add_enabled(self.db_worker.is_none()&&self.coverage_worker.is_none()&&!self.search_busy()&&self.db_load.is_none(),egui::Button::new("Rebuild discovery index")).on_hover_text("Repair old native manufacturer/category labels and duplicate groups without changing model IDs or command data.").clicked(){
                    let (tx,rx)=mpsc::channel();self.db_worker=Some(rx);
                    let cancel=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));self.db_cancel=Some(cancel.clone());
                    std::thread::spawn(move||{let _=tx.send(catalog_db::rebuild_discovery_index(&state_dir().join("catalog.sqlite3"),&cancel).map(|n|format!("Reviewed {n} indexed records; commands and model IDs retained.")));});
                }

                if ui
                    .add_enabled(
                        self.db_worker.is_none() && self.coverage_worker.is_none(),
                        egui::Button::new("Coverage report"),
                    )
                    .clicked()
                {
                    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                    self.db_cancel = Some(cancel.clone());
                    let (tx, rx) = mpsc::channel();
                    self.coverage_worker = Some(rx);
                    std::thread::spawn(move || {
                        let r = catalog_db::coverage(&state_dir().join("catalog.sqlite3"), &cancel)
                            .and_then(|v| {
                                serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
                            });
                        let _ = tx.send(r);
                    });
                }
                if ui.button("Export import issues…").clicked() {
                    if let Some(path) = file_save("PicoRem-import-diagnostics.jsonl", "jsonl") {
                        let r =
                            catalog_db::export_issues(&state_dir().join("catalog.sqlite3"), &path);
                        if let Some(n) = self.report(r) {
                            self.status = format!("Exported {n} recorded import issues.");
                        }
                    }
                }
            
    }

    fn library_tool_window(&mut self, ctx: &egui::Context) {
        let Some(tool) = self.library_tool else { return; };
        let mut open=true;
        egui::Window::new(tool.title()).id(egui::Id::new(("library-tool", tool as u8)))
            .open(&mut open).collapsible(false).resizable(true).default_width(660.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().id_salt(("tool-scroll", tool as u8))
                    .max_height((ctx.screen_rect().height()-140.).max(200.)).show(ui, |ui| {
                    match tool {
                        LibraryTool::Add => {
                            if ui.add(ui_skin::button(ui, "search", "Find an IR device")).clicked() {
                                self.set_library_scope(LibraryScope::Infrared);self.library_tool=None;
                            }
                            if ui.add(ui_skin::button(ui, "bluetooth", "Add or recover BLE host…")).clicked() {
                                self.library_tool=Some(LibraryTool::Bluetooth);
                            }
                            if ui.add(ui_skin::button(ui, "wifi", "Add MQTT device…")).clicked() {
                                self.mqtt_ui.new_device();
                                self.library_tool=Some(LibraryTool::Mqtt);
                            }
                            if ui.add(ui_skin::button(ui, "folder", "Import IR files…")).clicked() {
                                self.import_catalog();
                            }
                            if ui.add(ui_skin::button(ui, "edit", "Paste Pronto…")).clicked() {
                                self.pronto_open=true;self.library_tool=None;
                            }
                            if ui.add(ui_skin::button(ui, "remote", "Learned IR library…")).clicked() {
                                self.library_tool=Some(LibraryTool::Learned);
                            }
                            if ui.add(ui_skin::button(ui, "settings", "Catalog settings…")).clicked() {
                                self.library_tool=Some(LibraryTool::Sources);
                            }
                        }
                        LibraryTool::Bluetooth => {
                            self.hid_catalog_ui(ui);
                            if ui.add(ui_skin::button(ui, "edit", "Custom HID mappings…")).clicked() {
                                self.library_tool=Some(LibraryTool::HidMapping);
                            }
                        }
                        LibraryTool::HidMapping => self.hid_command_editor(ui),
                        LibraryTool::Mqtt => self.mqtt_mapping_ui(ui),
                        LibraryTool::MqttBrokers => self.mqtt_broker_ui(ui),
                        LibraryTool::Learned => self.learned_ui(ui),
                        LibraryTool::Sources => self.library_sources_ui(ui),
                        LibraryTool::Staging => self.stage_ui(ui),
                        LibraryTool::Diagnostics => self.library_diagnostics_ui(ui),
                        LibraryTool::LocalModel => self.local_catalog_ui(ui),
                    }
                    if ui.button("Close").clicked() { self.library_tool=None; self.mqtt_ui.reset_test_approval(); }
                });
            });
        if !open { self.library_tool=None; self.mqtt_ui.reset_test_approval(); }
    }

    fn library_dialogs(&mut self, ui: &mut egui::Ui) {
        if self.pronto_open {
            egui::Window::new("Paste Pronto learned codes").default_width(540.).show(ui.ctx(),|ui|{
                ui.label("Paste learned 0000 code or named lines. Data stays local until selected for transfer.");
                ui.text_edit_singleline(&mut self.pronto_name);ui.text_edit_multiline(&mut self.pronto_text);
                ui.horizontal(|ui|{
                    if ui.button("Import").clicked(){
                        let result=sources::parse(&format!("{}.pronto",self.pronto_name.trim()),&self.pronto_text,"local Pronto").and_then(|models|self.cat.add_models(models));
                        if let Some(n)=self.report(result){let saved=self.save_catalog();if self.report(saved).is_some(){if n>0{self.set_library_scope(LibraryScope::Local);self.select_model(self.cat.models.len()-1);self.library_tool=None;}self.pronto_open=false;self.status=format!("Imported {n} new Pronto model(s)");}}
                    }
                    if ui.button("Save to learned IR").clicked(){
                        let r=(||->Result<usize>{
                            let models=sources::parse(&format!("{}.pronto",self.pronto_name.trim()),&self.pronto_text,"user learned Pronto")?;
                            let mut next=self.ws.learned.clone();let mut n=0;
                            for m in &models{n+=learned::add_model(&mut next,m,&(0..m.commands.len()).collect::<Vec<_>>())?;}
                            self.commit_learned(next,false)?;Ok(n)
                        })();
                        if let Some(n)=self.report(r){self.pronto_open=false;self.status=format!("Saved {n} new learned Pronto records.");}
                    }
                    if ui.button("Cancel").clicked(){self.pronto_open=false;}
                });
            });
        }
        if let Some(index) = self.model {
            if let Some(model) = self.cat.models.get(index) {
                let commands: Vec<_> = model.commands.iter().cloned().collect();
                let real_model = model.source != "synthetic-demo";

                if self.live_dialog {
                    let test_model = model.clone();
                    let mut open = true;
                    egui::Window::new("Test a command").collapsible(false).open(&mut open).show(ui.ctx(),|ui|{
                        ui.label(format!("{} {}",test_model.brand,test_model.model));
                        let tested=commands.iter().enumerate().filter(|(n,v)|encode(v).is_ok_and(|(k,_)|k==0)&&self.observations.get(*n).is_some_and(|v|v.is_some())).count();
                        let eligible=commands.iter().filter(|v|encode(v).is_ok_and(|(k,_)|k==0)).count();
                        ui.label(format!("{tested} / {eligible} executable IR commands have recorded observations"));
                        if eligible>0{ui.add(egui::ProgressBar::new(tested as f32/eligible as f32));}
                        let old=self.live_index;
                        ui.add_enabled_ui(self.worker.is_none(),|ui|{
                            egui::ComboBox::from_id_salt("live-cmd").selected_text(commands.get(self.live_index).and_then(|v|v["name"].as_str()).unwrap_or("Select command")).show_ui(ui,|ui|{for (n,v) in commands.iter().enumerate(){ui.selectable_value(&mut self.live_index,n,v["name"].as_str().unwrap_or("Command"));}});
                        });
                        if old!=self.live_index{self.live_confirm=false;self.live_tested=None;}
                        ui.checkbox(&mut self.live_confirm,"I approve transmitting this specific command once");
                        let command=commands.get(self.live_index).and_then(|v|encode(v).ok()).filter(|(kind,_)|*kind<=1 && real_model);
                        let signature=commands.get(self.live_index).and_then(|v|command_manager::test_identity(&test_model,v).ok());
                        if ui.add_enabled(self.live_confirm&&command.is_some()&&signature.is_some()&&self.worker.is_none(),egui::Button::new("Send command once")).clicked(){
                            if let (Some((kind,b)),Some(id))=(command,signature.clone()){
                                self.live_confirm=false;self.live_tested=None;
                                self.run(move|c|{let message=if kind!=0{wireless::send_route(c,kind,&b)?}else{device::transmit_ir(c,&b)?};Ok(Worker::LiveTest(id,message))});
                            }
                        }
                        if let Some(v)=commands.get(self.live_index){
                            let valid=real_model&&encode(v).is_ok_and(|(kind,_)|kind==0);
                            let observed_ready=signature.is_some()&&self.live_tested==signature;
                            ui.label("Record the equipment response you personally observed after the one-shot send. A successful transfer is not proof of response.");
                            if observed_ready{ui.label("Send completed; observe the equipment before recording.");}
                            ui.horizontal(|ui|{
                                for observed in ["responded","no response"]{
                                    if ui.add_enabled(valid&&observed_ready&&self.worker.is_none(),egui::Button::new(observed)).clicked(){
                                        let r=catalog_db::record_observation(&state_dir().join("catalog.sqlite3"),&test_model,v,observed);
                                        if self.report(r).is_some(){self.observations=catalog_db::observations(&state_dir().join("catalog.sqlite3"),&test_model).unwrap_or_default();self.live_tested=None;self.status=format!("Recorded user observation: {observed}");}
                                    }
                                }
                            });
                            if let Some(Some(last))=self.observations.get(self.live_index){ui.weak(format!("Previous observation: {last}"));}
                        }
                        ui.separator();
                        let next=command_manager::next_test(&commands,&self.chosen,&self.observations);
                        if ui.add_enabled(real_model&&next.is_some()&&self.worker.is_none(),egui::Button::new("Select next untested IR command")).clicked(){
                            self.live_index=next.unwrap();self.live_confirm=false;self.live_tested=None;
                        }
                        if next.is_none(){ui.weak("No unobserved executable IR commands remain.");}
                        ui.weak("Selecting a candidate never sends a command automatically.");
                        if ui.button("Close").clicked(){self.live_dialog=false;self.live_confirm=false;self.live_tested=None;}
                    });
                    if !open {
                        self.live_dialog = false;
                        self.live_confirm = false;
                        self.live_tested = None;
                    }
                }
            }
        }
    }
    fn keypad(&mut self, ui: &mut egui::Ui) {
        if let Ok(i) = layout::base_info(&self.project.base) {
            egui::Grid::new("keypad-diagram")
                .num_columns(4)
                .spacing([3., 5.])
                .show(ui, |ui| {
                    for (n, key) in KEYS.iter().enumerate() {
                        let a = self.project.base[40 + n];
                        let caption = i
                            .names
                            .get(a as usize)
                            .map(String::as_str)
                            .unwrap_or("Unassigned");
                        if ui
                            .add_sized(
                                [42., 30.],
                                egui::Button::new(*key).selected(self.key_selected == Some(n)),
                            )
                            .on_hover_text(caption)
                            .clicked()
                        {
                            if self.preview {
                                self.simulate_press(key, a, false, 0);
                            } else {
                                self.clear_designer_selection();
                                self.key_selected = Some(n);
                            }
                        }
                        if n % 4 == 3 {
                            ui.end_row();
                        }
                    }
                });
            if self.preview {
                ui.label(
                    "Physical presses are simulated. Open Behavioral preview for hold timing.",
                );
                return;
            }
            if let Some(n) = self.key_selected {
                ui.label(format!("{} assignment", KEYS[n]));
                let mut a = self.project.base[40 + n] as u16;
                choose_command(ui, "physical-inspector", &command_labels(&i), &mut a, true);
                self.project.base[40 + n] = a as u8;
            }
            if ui.button("Auto-map missing keys").clicked() {
                let r = hybrid_layout::fill_missing(&mut self.project);
                if let Some(n) = self.report(r) {
                    self.status = format!("Mapped {n} previously unassigned controls. Use Suggest layout to rebuild touchscreen coverage if desired.");
                }
            }
            ui.collapsing("Navigation mappings", |ui| {
                for (n, label) in ["Up", "Left", "OK", "Right", "Down"].iter().enumerate() {
                    ui.label(*label);
                    let mut a = self.project.base[i.ext + 24 + n] as u16;
                    choose_command(ui, ("nav", n), &command_labels(&i), &mut a, true);
                    self.project.base[i.ext + 24 + n] = a as u8;
                }
            });
        } else {
            ui.label("No command base");
        }
    }
    fn appearance(&mut self, ui: &mut egui::Ui) {
        heading(
            ui,
            "Appearance",
            "Personalize PicoRem with native wallpapers, themes and startup preferences.",
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.worker.is_none(),
                    ui_skin::button(ui, "download", "Read remote appearance"),
                )
                .clicked()
            {
                self.run(|c| {
                    Ok(Worker::Appearance(
                        appearance::Appearance::decode(&c.request(38, &[])?)?,
                        appearance::directory(c)?,
                    ))
                });
            }
            if ui
                .add(ui_skin::button(ui, "usb", "Connect to PicoRem"))
                .clicked()
            {
                self.tab = 6;
            }
        });
        let width = ui.available_width();
        ui.horizontal_top(|ui|{
            let left=(width*0.62).min(width-250.);
            ui.allocate_ui_with_layout(Vec2::new(left,0.),egui::Layout::top_down(egui::Align::Min),|ui|{
        if let Some(current) = self.appearance.clone() {
            panel(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui_skin::section(ui,"palette","Customize");
                ui.label(RichText::new("Remote theme").strong());
                let tile=((ui.available_width()-24.)/4.).max(108.);
                ui.horizontal_wrapped(|ui|{
                    for (i,theme) in appearance::THEMES.iter().enumerate(){
                        let color=[Color32::from_rgb(56,65,78),Color32::from_rgb(135,113,194),Color32::from_rgb(185,127,62),Color32::from_rgb(220,227,238)][i];
                        if ui_skin::theme_swatch(ui,theme,color,self.theme==i as u8,tile).clicked(){self.theme=i as u8;}
                    }
                });
                ui.checkbox(&mut self.boot, "Startup animation");
                egui::ComboBox::from_id_salt("active-wall")
                    .selected_text(if self.active_wall == 255 {
                        "No wallpaper".into()
                    } else {
                        format!("Wallpaper {}", self.active_wall + 1)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.active_wall, 255, "None");
                        for w in &self.walls {
                            if w.used && !w.blocked {
                                ui.selectable_value(&mut self.active_wall, w.slot, &w.name);
                            }
                        }
                    });
                ui.checkbox(
                    &mut self.confirm,
                    "Approve changes to the connected PicoRem",
                );
                if ui
                    .add_enabled(
                        self.confirm && self.worker.is_none(),
                        ui_skin::button(ui,"check","Apply and verify appearance"),
                    )
                    .clicked()
                {
                    let (theme, boot, slot) = (self.theme, self.boot, self.active_wall);
                    self.run(move |c| {
                        Ok(Worker::Appearance(
                            current.apply(c, theme, boot, slot)?,
                            appearance::directory(c)?,
                        ))
                    });
                }
            });
            ui.add_space(12.);
            panel(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui_skin::section(ui,"image","Wallpapers");
                ui.weak("Select a real wallpaper slot from PicoRem.");
                let cols=if ui.available_width()>510.{3}else{2};
                let tile=(ui.available_width()-(cols-1) as f32*8.)/cols as f32;
                ui.horizontal_wrapped(|ui|{
                    for w in &self.walls{
                        let title=if w.used{w.name.as_str()}else{"Empty slot"};
                        let selected=self.wall_slot==w.slot;
                        let label=format!("{}  ·  {}\n{}",w.slot+1,title,if w.blocked{"Unavailable"}else if w.used{"Installed"}else{"Available"});
                        if ui.add_sized([tile.max(105.),62.],ui_skin::button(ui,"image",label).selected(selected)).clicked(){self.wall_slot=w.slot;}
                    }
                });
                ui_skin::divider(ui);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.wallpaper_fit, false, "Fill");
                    ui.selectable_value(&mut self.wallpaper_fit, true, "Fit");
                    if !self.wallpaper_fit {
                        egui::ComboBox::from_id_salt("wall-anchor")
                            .selected_text(
                                ["Center", "Top", "Bottom", "Left", "Right"][self.wallpaper_anchor],
                            )
                            .show_ui(ui, |ui| {
                                for (i, name) in ["Center", "Top", "Bottom", "Left", "Right"]
                                    .iter()
                                    .enumerate()
                                {
                                    ui.selectable_value(&mut self.wallpaper_anchor, i, *name);
                                }
                            });
                    }
                });
                if ui.add(ui_skin::button(ui,"upload","Choose image…")).clicked() {
                    self.wallpaper_path =
                        file_open("Wallpaper image", &["png", "jpg", "jpeg", "ico"]);
                    self.wall_preview = None;
                }
                if let Some(path) = self.wallpaper_path.clone() {
                    ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    if ui.add(ui_skin::button(ui,"image","Preview crop")).clicked() {
                        let r =
                            appearance::prepare(&path, self.wallpaper_fit, self.wallpaper_anchor)
                                .and_then(|p| appearance::as_rgb(&p));
                        if let Some(im) = self.report(r) {
                            self.wall_preview = Some(ui.ctx().load_texture(
                                "wall-preview",
                                egui::ColorImage::from_rgb([240, 320], im.as_raw()),
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                    }
                }
                if let Some(w) = self.walls.get(self.wall_slot as usize).cloned() {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                self.confirm
                                    && !w.blocked
                                    && self.wallpaper_path.is_some()
                                    && self.worker.is_none(),
                                ui_skin::button(ui,"upload","Upload / replace selected slot"),
                            )
                            .clicked()
                        {
                            let path = self.wallpaper_path.clone().unwrap();
                            let fit = self.wallpaper_fit;
                            let anchor = self.wallpaper_anchor;
                            let w = w.clone();
                            self.run(move |c| {
                                let data = appearance::prepare(&path, fit, anchor)?;
                                appearance::upload(
                                    c,
                                    &w,
                                    path.file_stem()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .as_ref(),
                                    &data,
                                )?;
                                Ok(Worker::Appearance(
                                    appearance::Appearance::decode(&c.request(38, &[])?)?,
                                    appearance::directory(c)?,
                                ))
                            });
                        }
                        if ui
                            .add_enabled(
                                w.used && self.worker.is_none(),
                                ui_skin::button(ui,"download","Download PNG"),
                            )
                            .clicked()
                        {
                            let w = w.clone();
                            self.run(move |c| {
                                Ok(Worker::Wallpaper(appearance::download(c, &w)?, w.name))
                            });
                        }
                        if ui
                            .add_enabled(
                                self.confirm && w.used && !w.blocked && self.worker.is_none(),
                                ui_skin::button(ui,"trash","Delete wallpaper"),
                            )
                            .clicked()
                        {
                            self.run(move |c| {
                                appearance::delete(c, &w)?;
                                Ok(Worker::Appearance(
                                    appearance::Appearance::decode(&c.request(38, &[])?)?,
                                    appearance::directory(c)?,
                                ))
                            });
                        }
                    });
                }
            });
        } else {
            panel(ui,|ui|{
                ui_skin::section(ui,"palette","Customize");
                ui.label("Read remote appearance to load your actual theme, wallpaper slots and startup settings.");
                ui.weak("No changes are applied until you explicitly approve and verify them.");
            });
        }
            });
            ui.allocate_ui_with_layout(Vec2::new((width-left-8.).max(220.),0.),egui::Layout::top_down(egui::Align::Min),|ui|{
                panel(ui,|ui|{
                    ui.set_min_width(ui.available_width());
                    ui_skin::section(ui,"remote","Preview");
                    if let Some(t)=&self.wall_preview{
                        let scale=((ui.available_width()-24.)/240.).clamp(0.45,1.05);
                        ui.vertical_centered(|ui|{
                            ui.image((t.id(),Vec2::new(240.*scale,320.*scale)));
                            ui.weak("Local wallpaper crop · not transferred");
                        });
                    }else{self.framed_profile_preview(ui,1.02);}
                    if ui.add(ui_skin::button(ui,"edit","Edit widgets and icons").min_size(Vec2::new(ui.available_width(),34.))).clicked(){self.tab=3;}
                    ui_skin::divider(ui);
                    ui_skin::section(ui,"info","Wallpaper storage");
                    ui.label("Converted to RGB565 for transfer.");
                    ui.weak("Existing flash allocations are preserved.");
                });
            });
        });
    }
    fn simulate_press(&mut self, label: &str, index: u8, touch: bool, duration: u32) {
        let hold = self
            .ws
            .contexts
            .iter()
            .find(|c| Some(&c.id) == self.ws.selected.as_ref())
            .and_then(|c| c.hold.get(label))
            .copied()
            .unwrap_or_default();
        let result = self
            .simulator
            .press(&self.project, label, index, touch, hold);
        if self.report(result).is_some() {
            self.simulator.advance(duration, self.ws.simulation_power);
            self.simulator.release();
        }
    }
    fn simulation_window(&mut self, ctx: &egui::Context) {
        if !self.sim_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Behavioral preview — offline")
            .open(&mut open)
            .default_width(580.)
            .default_height(500.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label("Deterministic PC simulation. No USB, Wi-Fi, IR or Bluetooth traffic.");
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} ms · {:?}",
                        self.simulator.now, self.simulator.power
                    ));
                    if let Some(n) = self.simulator.running() {
                        ui.label(format!("Activity: {n}"));
                    }
                    if self.simulator.transitioning() {
                        ui.label("Transition pending");
                    }
                    if ui.button("Reset").clicked() {
                        self.simulator = Default::default();
                    }
                });
                let info = layout::base_info(&self.project.base).ok();
                if let Some(info) = info {
                    let mut controls: Vec<(String, u8, bool)> = KEYS
                        .iter()
                        .enumerate()
                        .map(|(n, k)| (k.to_string(), self.project.base[40 + n], false))
                        .collect();
                    controls.extend(
                        ["Up", "Left", "OK", "Right", "Down"]
                            .iter()
                            .enumerate()
                            .map(|(n, k)| {
                                (
                                    format!("touch:{k}"),
                                    self.project.base[info.ext + 24 + n],
                                    true,
                                )
                            }),
                    );
                    for page in &self.project.pages {
                        for w in &page.widgets {
                            if w.kind == 1 && w.action < 256 {
                                controls.push((format!("touch:{}", w.label), w.action as u8, true));
                            }
                            if w.kind == 10 {
                                for (i, g) in ["Up", "Down", "Left", "Right", "Tap", "Long press"]
                                    .iter()
                                    .enumerate()
                                {
                                    controls.push((
                                        format!("touch:{} / {g}", w.label),
                                        w.gesture[i],
                                        true,
                                    ));
                                }
                            }
                        }
                    }
                    self.sim_control = self.sim_control.min(controls.len() - 1);
                    egui::ComboBox::from_id_salt("simulation-control")
                        .selected_text(&controls[self.sim_control].0)
                        .show_ui(ui, |ui| {
                            for (i, (label, idx, _)) in controls.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.sim_control,
                                    i,
                                    format!(
                                        "{label} — {}",
                                        info.names
                                            .get(*idx as usize)
                                            .map(String::as_str)
                                            .unwrap_or("Unassigned")
                                    ),
                                );
                            }
                        });
                    let (label, index, touch) = controls[self.sim_control].clone();
                    let mut policy = self
                        .ws
                        .contexts
                        .iter()
                        .find(|c| Some(&c.id) == self.ws.selected.as_ref())
                        .and_then(|c| c.hold.get(&label))
                        .copied()
                        .unwrap_or_default();
                    let before = policy;
                    if index != 255 && info.routes.get(index as usize) != Some(&3) {
                        ui.checkbox(&mut policy.repeat, "Simulate repeat while held (PC only)");
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Delay");
                            ui.add(
                                egui::DragValue::new(&mut policy.delay_ms)
                                    .range(100..=5000)
                                    .suffix(" ms"),
                            );
                            ui.label("Interval");
                            ui.add(
                                egui::DragValue::new(&mut policy.interval_ms)
                                    .range(100..=5000)
                                    .suffix(" ms"),
                            );
                        });
                        if policy != before {
                            if let Some(c) = self
                                .ws
                                .contexts
                                .iter_mut()
                                .find(|c| Some(&c.id) == self.ws.selected.as_ref())
                            {
                                c.hold.insert(label.clone(), policy);
                            }
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Tap").clicked() {
                            self.simulate_press(&label, index, touch, 0);
                        }
                        ui.add(
                            egui::DragValue::new(&mut self.sim_hold_ms)
                                .range(100..=120000)
                                .suffix(" ms"),
                        );
                        if ui.button("Press and hold").clicked() {
                            self.simulate_press(&label, index, touch, self.sim_hold_ms);
                        }
                    });
                    if info.kind == 1 && ui.button("Start selected activity").clicked() {
                        let r = self.simulator.start_activity(&self.project);
                        self.report(r);
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("End running activity").clicked() {
                        let r = self.simulator.stop_activity();
                        self.report(r);
                    }
                    if ui.button("Cancel transition").clicked() {
                        self.simulator.cancel_activity();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.sim_advance_ms)
                            .range(0..=120000)
                            .suffix(" ms"),
                    );
                    if ui.button("Advance time").clicked() {
                        self.simulator
                            .advance(self.sim_advance_ms, self.ws.simulation_power);
                    }
                    if ui.button("Copy event log").clicked() {
                        ui.ctx().copy_text(
                            self.simulator
                                .events
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("sim-log")
                    .max_height(240.)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.simulator.events {
                            ui.monospace(line);
                        }
                    });
            });
        self.sim_open = open;
    }
    fn activities(&mut self, ui: &mut egui::Ui) {
        ui.heading("Activity sequences");
        ui.label("Start and stop steps execute on PicoRem. Existing retention tags and macro records are preserved.");
        let Ok(info) = layout::base_info(&self.project.base) else {
            ui.label("Load a command base first.");
            return;
        };
        let Ok((mut start, mut stop)) = layout::activity_steps(&self.project.base) else {
            return;
        };
        let mut kind = info.kind == 1;
        let old_kind = kind;
        let before = (start.clone(), stop.clone());
        ui.checkbox(&mut kind, "Treat this profile as an activity");
        let leaf: Vec<String> = info
            .names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if info.routes[i] == 3 {
                    format!("{n} (macro — not allowed)")
                } else {
                    n.clone()
                }
            })
            .collect();
        if kind {
            let mut saved_macro = false;
            ui.collapsing("Create or edit a button sequence / macro", |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("New macro").clicked() {
                        self.macro_edit = None;
                        self.macro_steps.clear();
                        self.macro_label = "Action sequence".into();
                    }
                    for (n, name) in info
                        .names
                        .iter()
                        .enumerate()
                        .filter(|(n, _)| info.routes[*n] == 3)
                    {
                        if ui
                            .selectable_label(self.macro_edit == Some(n), name)
                            .clicked()
                        {
                            let r = studio_tools::macro_steps(&self.project, n);
                            if let Some(steps) = self.report(r) {
                                self.macro_edit = Some(n);
                                self.macro_label = name.clone();
                                self.macro_steps = steps;
                            }
                        }
                    }
                });
                ui.text_edit_singleline(&mut self.macro_label);
                let mut remove = None;
                let mut reorder = None;
                let count = self.macro_steps.len();
                for (n, (command, delay)) in self.macro_steps.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(("macro-step", n))
                            .selected_text(
                                info.names
                                    .get(*command as usize)
                                    .map(String::as_str)
                                    .unwrap_or("Command"),
                            )
                            .show_ui(ui, |ui| {
                                for (j, name) in info.names.iter().enumerate() {
                                    if info.routes[j] != 3 {
                                        ui.selectable_value(command, j as u8, format!("{} [{}]", name, match info.routes[j] { 0=>"IR", 1=>"UDP", 2=>"GATT", 4=>"HID", 5=>"MQTT", _=>"Unknown" }));
                                    }
                                }
                            });
                        ui.add(egui::DragValue::new(delay).range(0..=30000).suffix(" ms"));
                        if ui.add_enabled(n > 0, egui::Button::new("↑")).clicked() {
                            reorder = Some((n, n - 1));
                        }
                        if ui
                            .add_enabled(n + 1 < count, egui::Button::new("↓"))
                            .clicked()
                        {
                            reorder = Some((n, n + 1));
                        }
                        if ui.button("Remove").clicked() {
                            remove = Some(n);
                        }
                    });
                }
                if let Some((a, b)) = reorder {
                    self.macro_steps.swap(a, b);
                }
                if let Some(n) = remove {
                    self.macro_steps.remove(n);
                }
                if ui
                    .add_enabled(self.macro_steps.len() < 32, egui::Button::new("+ Step"))
                    .clicked()
                {
                    if let Some(n) = info.routes.iter().position(|r| *r != 3) {
                        self.macro_steps.push((n as u8, 0));
                    }
                }
                if ui
                    .add_enabled(
                        !self.macro_steps.is_empty(),
                        egui::Button::new("Save sequence command"),
                    )
                    .clicked()
                {
                    let mut data = vec![];
                    for (n, delay) in &self.macro_steps {
                        data.push(*n);
                        data.extend(delay.to_le_bytes());
                    }
                    let r = if let Some(idx) = self.macro_edit {
                        studio_tools::replace_macro(
                            &mut self.project,
                            idx,
                            &self.macro_label,
                            &self.macro_steps,
                        )
                    } else {
                        workspace::append_command(&mut self.project, &self.macro_label, 3, &data)
                            .map(|_| ())
                    };
                    if self.report(r).is_some() {
                        self.macro_steps.clear();
                        self.macro_edit = None;
                        saved_macro = true;
                        self.status =
                            "Macro saved; existing assignments retained. Review in Designer."
                                .into();
                    }
                }
            });
            if saved_macro {
                return;
            }
        }
        if kind {
            ui.vertical(|ui| {
                for (label, steps) in [("Start sequence", &mut start), ("Stop sequence", &mut stop)]
                {
                    ui.separator();
                    ui.heading(label);
                    let mut remove = None;
                    let mut move_up = None;
                    let mut move_down=None;
                    let count=steps.len();
                    for (i, step) in steps.iter_mut().enumerate() {
                        ui.push_id((label, i), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!("{}", i + 1));
                                let previous=step.command;
                                egui::ComboBox::from_id_salt("step")
                                    .selected_text(
                                        leaf.get(step.command as usize)
                                            .map(String::as_str)
                                            .unwrap_or("Invalid"),
                                    )
                                    .show_ui(ui, |ui| {
                                        for (j, n) in leaf.iter().enumerate() {
                                            if info.routes[j] != 3 {
                                                ui.selectable_value(&mut step.command, j as u8, n);
                                            }
                                        }
                                    });
                                if previous!=step.command{step.retain=[0;8];self.retain_edit=None;self.retain_approved=false;}
                                ui.label("Delay ms");
                                ui.add(egui::DragValue::new(&mut step.delay_ms).range(0..=30000));
                                ui.label(if step.retain == [0; 8] {
                                    "No retain tag".into()
                                } else {
                                    format!(
                                        "Retain: {}",
                                        step.retain
                                            .iter()
                                            .map(|b| format!("{b:02x}"))
                                            .collect::<String>()
                                    )
                                });
                                if ui.button("Shared equipment…").clicked(){
                                    self.retain_edit=Some((label,i));
                                    self.retain_name=if step.retain==[0;8]{String::new()}else{format!("#{}",step.retain.iter().map(|b|format!("{b:02x}")).collect::<String>())};
                                    self.retain_approved=false;
                                }
                                if ui.add_enabled(i+1<count,egui::Button::new("↓")).clicked(){move_down=Some(i);}
                                if ui
                                    .add_enabled(i > 0, egui::Button::new("↑"))
                                    .clicked()
                                {
                                    move_up = Some(i);
                                }
                                if ui.button("Remove").clicked() {
                                    remove = Some(i);
                                }
                            });
                            if self.retain_edit==Some((label,i)){
                                ui.text_edit_singleline(&mut self.retain_name);
                                ui.checkbox(&mut self.retain_approved,"Confirmed discrete power command; same tag in both activities' start and stop.");
                                ui.horizontal_wrapped(|ui|{
                                    if ui.add_enabled(self.retain_name.trim().is_empty()||self.retain_approved,egui::Button::new("Apply tag")).clicked(){
                                        let r=studio_tools::retain_tag(&self.retain_name);
                                        if let Some(t)=self.report(r){step.retain=t;self.retain_edit=None;self.retain_approved=false;}
                                    }
                                    if ui.button("Clear").clicked(){step.retain=[0;8];self.retain_edit=None;}
                                    if ui.button("Cancel").clicked(){self.retain_edit=None;}
                                });
                            }
                        });
                    }
                    if let Some(i) = move_up {steps.swap(i, i - 1);self.retain_edit=None;}
                    if let Some(i) = move_down {steps.swap(i, i + 1);self.retain_edit=None;}
                    if let Some(i) = remove {steps.remove(i);self.retain_edit=None;}
                    if ui
                        .add_enabled(
                            steps.len() < 64 && info.routes.iter().any(|x| *x != 3),
                            egui::Button::new("+ Step"),
                        )
                        .clicked()
                    {
                        if let Some(j) = info.routes.iter().position(|x| *x != 3) {
                            steps.push(layout::ActivityStep {
                                command: j as u8,
                                delay_ms: 0,
                                retain: [0; 8],
                            });
                        }
                    }
                }
            });
        }
        if kind != old_kind || (start.clone(), stop.clone()) != before {
            let result = layout::set_activity(&self.project.base, kind, &start, &stop);
            if let Some(b) = self.report(result) {
                self.project.base = b;
                self.status =
                    "Activity updated locally. Add start/stop widgets in Designer.".into();
            }
        }
    }
    fn invalidate_remote(&mut self) {
        self.mqtt_ui.reset_remote();
        self.info = None;
        self.remote = None;
        self.entries.clear();
        self.entry = None;
        self.appearance = None;
        self.walls.clear();
        self.inspection.clear();
        self.connection_error.clear();
        self.recovered = None;
        self.recover_chosen.clear();
        self.recover_message.clear();
        self.runtime.clear();
        self.reviewed = None;
        self.live_confirm = false;
        self.live_tested = None;
        self.confirm = false;
        self.sync_confirm = false;
        self.profile_confirm = false;
        self.power_confirm = false;
        self.route_confirm = false;
        self.bridge_report.clear();
    }
    fn accept_inspection(&mut self, snapshot: device::Inspection) {
        self.info = Some(snapshot.info.clone());
        self.entries = snapshot
            .directory
            .as_ref()
            .map(|d| d.entries.clone())
            .unwrap_or_default();
        self.entry = None;
        if let Some(p) = &snapshot.power {
            self.power = p.policy.clone();
        }
        if let Some(r) = &snapshot.runtime {
            self.fixed_cpu = r.fixed;
            self.runtime = r.summary();
        }
        self.inspection = snapshot.report.clone();
        self.connection_error.clear();
        self.status = format!(
            "Connected · Firmware {} · {} installed profiles",
            snapshot.info.version,
            self.entries.len()
        );
        self.remote = Some(snapshot);
        self.reviewed = None;
    }
    fn connection_panel(&mut self, ui: &mut egui::Ui) {
        let idle = self.worker.is_none();
        device_panel(ui, |ui| {
            ui.add_enabled_ui(idle, |ui| {
                let mut changed = false;
                ui.horizontal(|ui| {
                    changed |= ui.selectable_value(&mut self.wifi, false, "USB").changed();
                    changed |= ui.selectable_value(&mut self.wifi, true, "Wi-Fi").changed();
                });
                if self.wifi {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("IPv4 address");
                        changed |= ui.text_edit_singleline(&mut self.ip).changed();
                        ui.label("Studio code");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut self.key).password(true))
                            .changed();
                    });
                } else {
                    let old = self.port.clone();
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("selected-com")
                            .selected_text(if self.port.is_empty() {
                                "Choose port"
                            } else {
                                &self.port
                            })
                            .show_ui(ui, |ui| {
                                for (port, label) in &self.port_labels {
                                    ui.selectable_value(&mut self.port, port.clone(), label);
                                }
                            });
                        if ui.button("Refresh ports").clicked() {
                            self.refresh_ports();
                        }
                    });
                    changed |= old != self.port;
                }
                if changed {
                    self.update_confirm = false;
                    self.update_code.clear();
                    self.update_progress = None;
                    self.update_message.clear();
                    self.invalidate_remote();
                    self.status = "Target changed — inspect or review PicoRem.".into();
                }
                if ui
                    .add_enabled(
                        if self.wifi {
                            !self.ip.is_empty() && !self.key.is_empty()
                        } else {
                            !self.port.is_empty()
                        },
                        egui::Button::new("Inspect / refresh"),
                    )
                    .clicked()
                {
                    self.run(|c| device::inspect(c).map(Worker::Inspect));
                }
            });
            if let Some(i) = &self.info {
                ui.label(RichText::new(format!("Firmware {}", i.version)).strong());
            } else {
                ui.label("No verified connection. Select the PicoRem port or Wi-Fi target and inspect.");
            }
            ui.weak("Battery-powered PicoRem in deep sleep (RP2040 r0.20.1+) requires a physical button press before USB or Wi-Fi can respond.");
            if !self.wifi && !self.connection_error.is_empty() {
                ui.collapsing("USB connection error details", |ui| {
                    ui.label(&self.connection_error);
                    if ui.button("Copy complete USB error").clicked() {
                        ui.ctx().copy_text(format!(
                            "PicoRem Studio r{}\nPort: {}\n{}",
                            env!("CARGO_PKG_VERSION"),
                            self.port,
                            self.connection_error
                        ));
                    }
                });
            }
            if !self.wifi && self.inspection.contains("GET_INFO verified") {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Native USB serial connection · verified");
                    if ui.button("Copy inspection report").clicked() {
                        ui.ctx().copy_text(self.inspection.clone());
                    }
                });
            }
            if let Some(snapshot) = &self.remote {
                ui.horizontal_wrapped(|ui| {
                    if let Some(b) = &snapshot.battery {
                        ui.label(b.summary());
                    }
                    if let Some(d) = &snapshot.directory {
                        ui.label(format!("Profiles: {} / {}", d.entries.len(), d.capacity));
                    }
                    if let Some(p) = &snapshot.profile {
                        ui.label(if p.available() && p.persistent() {
                            "Persistent storage ready"
                        } else {
                            "Storage unavailable or RAM-only"
                        });
                    }
                });
            }
        });
        ui.add_space(10.);
    }
    fn open_recovery(&mut self) {
        self.tab = 6;
        self.start_recovery(None);
    }
    fn start_recovery(&mut self, only: Option<Entry>) {
        if self.worker.is_some() {
            return;
        }
        if (!self.wifi && self.port.is_empty())
            || (self.wifi && (self.ip.is_empty() || self.key.is_empty()))
        {
            self.recover_message =
                "Select PicoRem USB port or Wi-Fi connection above, then Read profiles.".into();
            return;
        }
        self.recovered = None;
        self.recover_chosen.clear();
        self.recover_copies = false;
        self.recover_message =
            "Reading stored profiles; nothing on PicoRem will be changed.".into();
        self.run(move |c| recovery::read(c, only.as_ref()).map(Worker::Recovered));
    }
    fn import_recovery(&mut self) {
        if self.workspace_read_error {
            self.recover_message = "Existing local workspace could not be loaded; it will not be overwritten. Save exact images and repair the workspace before importing.".into();
            return;
        }
        self.stash();
        let Some(report) = self.recovered.as_ref() else {
            return;
        };
        let mut candidate = self.ws.clone();
        let result = recovery::import_selected(
            &mut candidate,
            report,
            &self.recover_chosen,
            self.recover_copies,
        );
        match result {
            Ok(r) => {
                if r.imported.is_empty() {
                    self.recover_message = format!(
                        "No new profiles imported. Existing local identities retained: {}.",
                        r.skipped.join(", ")
                    );
                    self.status = self.recover_message.clone();
                    return;
                }
                if let Err(e) = candidate.save(&state_dir().join("studio-workspace.json")) {
                    self.recover_message = format!("Recovery read succeeded, but local workspace could not be saved: {e}. Existing workspace unchanged.");
                    self.status = self.recover_message.clone();
                    return;
                }
                self.ws = candidate;
                self.last_saved = serde_json::to_vec(&self.ws).unwrap_or_default();
                if let Some(c) = self
                    .ws
                    .contexts
                    .iter()
                    .find(|c| Some(&c.id) == self.ws.selected.as_ref())
                {
                    self.project = c.project.clone();
                    self.tab = if c.activity() { 2 } else { 1 };
                    self.page = 0;
                    self.selected = None;
                    self.preview = false;
                    self.path = None;
                    self.reviewed = None;
                    self.sync_confirm = false;
                }
                self.recover_message = format!("Saved {} recovered configurations locally: {}. {} existing identities retained.",
                    r.imported.len(), r.imported.join(", "), r.skipped.len());
                self.status = self.recover_message.clone();
                self.recover_chosen.fill(false);
            }
            Err(e) => {
                self.recover_message = format!("Import failed: {e}");
                self.status = self.recover_message.clone();
            }
        }
    }
    fn recovery_panel(&mut self, ui: &mut egui::Ui) {
        device_panel(ui, |ui| {
            ui.heading("Recover devices and activities");
            ui.label("Read stored profiles into Studio. Recovery does not change the remote.");
            let idle = self.worker.is_none();
            if ui
                .add_enabled(idle, egui::Button::new("Read profiles from PicoRem"))
                .clicked()
            {
                self.start_recovery(None);
            }
            if !self.recover_message.is_empty() {
                ui.label(&self.recover_message);
            }
            if !self.connection_error.is_empty() {
                ui.label(&self.connection_error);
                if ui.button("Copy recovery error").clicked() {
                    ui.ctx().copy_text(self.connection_error.clone());
                }
            }
            let mut import = false;
            if let Some(report) = &self.recovered {
                ui.horizontal(|ui| {
                    if ui.button("Select all recoverable").clicked() {
                        self.recover_chosen =
                            report.records.iter().map(|r| r.project.is_some()).collect();
                    }
                    if ui.button("Select none").clicked() {
                        self.recover_chosen.fill(false);
                    }
                    if ui.button("Copy read report").clicked() {
                        let mut out = format!(
                            "PicoRem Studio r{}\n{}\n{} installed profiles\n",
                            env!("CARGO_PKG_VERSION"),
                            report.transport,
                            report.directory.entries.len()
                        );
                        for row in &report.records {
                            out.push_str(&format!(
                                "Slot {} / {} / {} bytes: {}\n",
                                row.entry.slot,
                                row.entry.name,
                                row.entry.size,
                                row.error.as_deref().unwrap_or("CRC verified; editable")
                            ));
                        }
                        ui.ctx().copy_text(out);
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("recovery-rows")
                    .max_height(240.)
                    .show(ui, |ui| {
                        for (idx, row) in report.records.iter().enumerate() {
                            ui.horizontal_wrapped(|ui| {
                                if let Some(checked) = self.recover_chosen.get_mut(idx) {
                                    ui.add_enabled(
                                        row.project.is_some(),
                                        egui::Checkbox::new(
                                            checked,
                                            format!(
                                                "{} · {} · {} commands",
                                                row.entry.name,
                                                if row.entry.kind == 1 {
                                                    "Activity"
                                                } else {
                                                    "Device"
                                                },
                                                row.entry.count
                                            ),
                                        ),
                                    );
                                }
                                if let Some(bytes) = &row.raw {
                                    if ui.button("Save exact…").clicked() {
                                        let ext = if bytes.starts_with(b"PDP4") {
                                            "pdp4"
                                        } else {
                                            "pdp"
                                        };
                                        if let Some(path) =
                                            file_save(&format!("{}.{ext}", row.entry.name), ext)
                                        {
                                            match write_new(&path, bytes) {
                                                Ok(()) => {
                                                    self.recover_message = format!(
                                                        "Saved CRC-verified original: {}",
                                                        row.entry.name
                                                    )
                                                }
                                                Err(e) => {
                                                    self.recover_message =
                                                        format!("Save failed: {e}")
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                            if let Some(e) = &row.error {
                                ui.colored_label(Color32::from_rgb(215, 164, 70), e);
                            } else {
                                ui.label("CRC verified · ready to import");
                            }
                            ui.separator();
                        }
                    });
                ui.checkbox(
                    &mut self.recover_copies,
                    "For identities already in Studio, create separate recovered copies",
                );
                import = ui
                    .add_enabled(
                        idle && self.recover_chosen.iter().any(|b| *b),
                        egui::Button::new("Import selected locally"),
                    )
                    .clicked();
            }
            if import {
                self.import_recovery();
            }
        });
        ui.add_space(10.);
    }
    fn firmware_update_panel(&mut self, ui: &mut egui::Ui) {
        let active = self.update_progress_rx.is_some();
        egui::CollapsingHeader::new("Wireless firmware update")
            .default_open(self.wifi)
            .show(ui, |ui| {
                if !self.wifi && !active {
                    ui.label("Select Wi-Fi above to stage an RP2040 firmware update.");
                    return;
                }
                ui.label("On PicoRem, enable its firmware update screen and keep USB power connected. Enter the separate update code shown there, not the Studio code.");
                ui.label(format!("Target: {}", self.ip));
                ui.add_enabled_ui(self.worker.is_none(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(ui_skin::button(ui, "folder", "Choose firmware…")).clicked() {
                            if let Some(path) = file_open("PicoRem RP2040 firmware", &["bin", "pru", "pupdate"]) {
                                self.update_confirm = false;
                                self.update_file = None;
                                self.update_progress = None;
                                match bounded(&path, firmware_update::MAX_PACKAGE as u64)
                                    .and_then(firmware_update::prepare) {
                                    Ok(bytes) => {
                                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                                        self.update_file = Some((name, bytes));
                                        self.update_message = "Local RP2040 image identity, vectors and CRC checked. Ready for staging.".into();
                                    }
                                    Err(e) => self.update_message = format!("Firmware rejected: {e}"),
                                }
                            }
                        }
                        if let Some((name, bytes)) = &self.update_file {
                            ui.label(format!("{name} · {} bytes", bytes.len() - 64));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Update code");
                        if ui.add(egui::TextEdit::singleline(&mut self.update_code).password(true)
                            .char_limit(8).desired_width(116.)).changed() {
                            self.update_confirm = false;
                        }
                    });
                    ui.checkbox(&mut self.update_confirm, "I approve staging or discarding firmware on this target (installation requires local confirmation).");
                    let authorized = self.update_confirm
                        && firmware_update::valid_code(self.update_code.trim())
                        && picorem_studio::protocol::local_ip(self.ip.trim()).is_ok();
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(authorized && self.update_file.is_some(),
                            ui_skin::button(ui, "upload", "Stage / resume update")).clicked() {
                            self.run_update(false);
                        }
                        if ui.add_enabled(authorized, egui::Button::new("Discard staged update")).clicked() {
                            self.run_update(true);
                        }
                    });
                });
                if let Some(p) = &self.update_progress {
                    ui.add(egui::ProgressBar::new(p.received as f32 / p.total.max(1) as f32)
                        .text(format!("{} / {} bytes committed", p.received, p.total)));
                    if active { ui.label(&p.message); }
                }
                if let Some(stop) = &self.update_cancel {
                    let requested = stop.load(std::sync::atomic::Ordering::Relaxed);
                    if ui.add_enabled(!requested, egui::Button::new("Cancel staging")).clicked() {
                        stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if requested { ui.label("Waiting for the current request before cancelling…"); }
                }
                if !self.update_message.is_empty() {
                    ui.label(&self.update_message);
                }
                ui.weak("No automatic installation. If the connection drops, keep PicoRem powered and retry with the same image and update code before the session expires.");
            });
        ui.add_space(8.);
    }
    fn device(&mut self, ui: &mut egui::Ui) {
        heading(
            ui,
            "My PicoRem",
            "Read and manage the device, installed profiles and power settings.",
        );
        self.connection_panel(ui);
        self.firmware_update_panel(ui);
        let idle = self.worker.is_none();
        self.recovery_panel(ui);
        ui.add_enabled_ui(idle, |ui| {
            device_panel(ui, |ui| {
                ui.heading("Installed profiles");
                if self.remote.is_none() && self.recovered.is_none() {
                    ui.label("Inspect PicoRem or Read profiles to enumerate installed profiles.");
                } else if self.entries.is_empty() {
                    ui.label("No installed profiles.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("installed-profile-list")
                    .max_height(200.)
                    .show(ui, |ui| {
                        egui::Grid::new("installed-profile-grid")
                            .striped(true)
                            .num_columns(4)
                            .show(ui, |ui| {
                                for h in ["Profile", "Type", "Commands", "Size"] {
                                    ui.strong(h);
                                }
                                ui.end_row();
                                for (j, e) in self.entries.iter().enumerate() {
                                    if ui
                                        .selectable_label(
                                            self.entry == Some(j),
                                            format!(
                                                "{}{}",
                                                if e.active { "●  " } else { "" },
                                                e.name
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.entry = Some(j);
                                        self.profile_confirm = false;
                                    }
                                    ui.label(if e.kind == 1 { "Activity" } else { "Device" });
                                    ui.label(e.count.to_string());
                                    ui.label(format!("{} B", e.size));
                                    ui.end_row();
                                }
                            });
                    });
                if let Some(e) = self.entry.and_then(|i| self.entries.get(i)).cloned() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Save exact profile…").clicked() {
                            let e = e.clone();
                            self.run(move |c| {
                                c.read_profile_raw(&e).map(|b| Worker::Pulled(b, e.name))
                            });
                        }
                        if ui.button("Recover into Studio").clicked() {
                            let e = e.clone();
                            self.start_recovery(Some(e));
                        }
                    });
                    ui.checkbox(
                        &mut self.profile_confirm,
                        "Approve changing this selected installed profile",
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.profile_confirm && !e.active,
                                egui::Button::new("Make active"),
                            )
                            .clicked()
                        {
                            let e = e.clone();
                            self.run(move |c| {
                                c.select(&e)?;
                                Ok(mutation(c, "Profile selected and verified".into()))
                            });
                        }
                        if ui
                            .add_enabled(self.profile_confirm, egui::Button::new("Delete selected"))
                            .clicked()
                        {
                            self.run(move |c| {
                                c.delete(&e)?;
                                Ok(mutation(c, "Profile removed and verified".into()))
                            });
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui.button("Review & Sync…").clicked() {
                        self.tab = 10;
                        self.sync_confirm = false;
                    }
                    if ui.button("Backup & Recovery").clicked() {
                        self.tab = 7;
                    }
                });
            });
            ui.add_space(10.);
            device_panel(ui, |ui| {
                ui.heading("Power and CPU policy");
                let read = self.remote.as_ref().and_then(|r| r.power.as_ref());
                if let Some(p) = read {
                    ui.label(format!(
                        "{} · generation {} · {}",
                        if p.persistent && !p.dirty {
                            "Saved in flash"
                        } else {
                            "Not saved or changes pending"
                        },
                        p.generation,
                        device::PowerState::stage_label(p.stage)
                    ));
                } else {
                    ui.label("Inspect PicoRem to load its saved settings before editing.");
                }
                let loaded = read.is_some();
                ui.add_enabled_ui(loaded, |ui| {
                    let mut changed = ui
                        .add(
                            egui::Slider::new(&mut self.power.brightness, 10..=100)
                                .text("Brightness %"),
                        )
                        .changed();
                    ui.horizontal_wrapped(|ui| {
                        for (label, v) in [
                            ("Dim (s)", &mut self.power.dim),
                            ("Light sleep (s)", &mut self.power.sleep),
                            ("Deep sleep / idle (s)", &mut self.power.idle),
                        ] {
                            ui.label(label);
                            changed |= ui.add(egui::DragValue::new(v).range(0..=86400)).changed();
                        }
                    });
                    ui.weak("Timeouts are measured from the last local input; 0 disables that threshold. Factory defaults on r0.20.1+: dim 10 s, light sleep 30 s, deep sleep 60 s. Existing saved values are unchanged.");
                    ui.weak("Light sleep: touch or button wake. Deep sleep on battery (r0.20.1+): physical button wake only, after pending operations finish. The modem manages its own power independently.");
                    if self.remote.as_ref().is_some_and(|r| r.runtime.is_some()) {
                        changed |= ui
                            .checkbox(&mut self.fixed_cpu, "Keep CPU at boot clock")
                            .changed();
                        ui.label(&self.runtime);
                    }
                    if changed {
                        self.power_confirm = false;
                    }
                    ui.checkbox(
                        &mut self.power_confirm,
                        "Approve updating the remote power and CPU policy",
                    );
                    if ui
                        .add_enabled(
                            self.power_confirm && self.power.encode().is_ok(),
                            egui::Button::new("Apply & verify"),
                        )
                        .clicked()
                    {
                        let p = self.power.clone();
                        let saved = self
                            .remote
                            .as_ref()
                            .and_then(|r| r.power.as_ref())
                            .cloned()
                            .unwrap();
                        let fixed = self
                            .remote
                            .as_ref()
                            .and_then(|r| r.runtime.as_ref())
                            .map(|_| self.fixed_cpu);
                        self.run(move |c| {
                            let current = device::PowerState::decode(&c.request(36, &[])?)?;
                            if current.generation != saved.generation
                                || current.policy != saved.policy
                                || current.dirty != saved.dirty
                            {
                                return Err(
                                    "Remote power policy changed; refresh before writing".into()
                                );
                            }
                            device::apply_power(c, &p, fixed)?;
                            Ok(mutation(
                                c,
                                "Power and CPU policy saved and verified".into(),
                            ))
                        });
                    }
                });
                if ui.button("Read power / runtime").clicked() {
                    self.run(|c| device::inspect(c).map(Worker::Inspect));
                }
            });
        });
        if idle && self.wifi {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.lan_worker.is_none(),
                        egui::Button::new("Discover PicoRem on local network"),
                    )
                    .clicked()
                {
                    let (tx, rx) = mpsc::channel();
                    self.lan_worker = Some(rx);
                    self.status = "Discovering PicoRem on the local subnet…".into();
                    std::thread::spawn(move || {
                        let _ = tx.send(maintenance::discover());
                    });
                }
                for ip in self.discovered.clone() {
                    if ui.selectable_label(self.ip == ip, &ip).clicked() {
                        if self.ip != ip {
                            self.update_confirm = false;
                            self.update_code.clear();
                            self.update_progress = None;
                            self.update_message.clear();
                        }
                        self.ip = ip;
                        self.invalidate_remote();
                    }
                }
            });

        }
        if idle {
            ui.collapsing("MQTT broker configuration", |ui| self.mqtt_broker_ui(ui));
            ui.collapsing("Wi-Fi setup over USB", |ui| {
                if self.wifi {
                    ui.label("Switch to USB to provision the ESP32.");
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.button("Scan Wi-Fi networks").clicked() {
                        self.run(|c| wireless::scan(c).map(Worker::AccessPoints));
                    }
                    if ui.button("Read saved network").clicked() {
                        self.run(|c| wireless::saved(c, false).map(Worker::Message));
                    }
                });
                for ap in &self.aps {
                    let name = String::from_utf8_lossy(&ap.ssid).into_owned();
                    if ui
                        .selectable_label(
                            self.ssid == name,
                            format!(
                                "{} · {} dBm · channel {} · security {}",
                                name, ap.rssi, ap.channel, ap.auth
                            ),
                        )
                        .clicked()
                    {
                        self.ssid = name;
                    }
                }
                ui.label("SSID");
                ui.text_edit_singleline(&mut self.ssid);
                ui.label("Password");
                ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
                ui.checkbox(&mut self.confirm, "Approve saved network change");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.confirm && !self.ssid.is_empty(),
                            egui::Button::new("Test and save network"),
                        )
                        .clicked()
                    {
                        let ssid = self.ssid.clone();
                        let password = std::mem::take(&mut self.password);
                        self.run(move |c| {
                            wireless::provision(c, ssid.as_bytes(), password.as_bytes())
                                .map(Worker::Message)
                        });
                    }
                    if ui
                        .add_enabled(self.confirm, egui::Button::new("Forget saved network"))
                        .clicked()
                    {
                        self.run(|c| wireless::saved(c, true).map(Worker::Message));
                    }
                });
                ui.label("Bluetooth pairing remains on PicoRem. Manual diagnostic tests use known public/random addresses.");
                ui.separator();
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Read modem diagnostics").clicked(){self.run(|c|wireless::diagnostic(c).map(Worker::BridgeReport));}
                    if ui.button("Scan Bluetooth LE").clicked(){self.run(|c|wireless::scan_ble(c).map(Worker::BridgeReport));}
                    egui::ComboBox::from_id_salt("led-color").selected_text(["Off","Red","Green","Blue","Yellow","Purple","Orange"][self.led_color as usize]).show_ui(ui,|ui|{
                        for (i,n) in ["Off","Red","Green","Blue","Yellow","Purple","Orange"].iter().enumerate(){ui.selectable_value(&mut self.led_color,i as u8,*n);}
                    });
                    if ui.button("Test LED").clicked(){let color=self.led_color;self.run(move|c|wireless::led(c,color).map(Worker::BridgeReport));}
                });
                ui.collapsing("Wireless command editor and tests",|ui|self.wireless_editor(ui,true));
                if !self.bridge_report.is_empty(){ui.label(&self.bridge_report);}
            });
            ui.collapsing("Advanced device inspection", |ui| {
                if ui.button("Refresh protocol / partition report").clicked() {
                    self.run(|c| device::inspect(c).map(Worker::Inspect));
                }
                ui.monospace(if self.inspection.is_empty() {
                    "No report yet."
                } else {
                    &self.inspection
                });
            });
        }
        if !idle {
            ui.spinner();
            ui.label("Working — do not unplug or close the remote session.");
        }
    }
}
fn command_labels(i: &layout::BaseInfo) -> Vec<String> {
    i.names.iter().zip(&i.routes).map(|(name, route)| {
        let label = match route { 0 => "IR", 1 => "UDP", 2 => "GATT", 3 => "Sequence", 4 => "HID", 5 => "MQTT", _ => "Unknown" };
        format!("{name} [{label}]")
    }).collect()
}
fn choose_command(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    names: &[String],
    v: &mut u16,
    unmapped: bool,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(
            names
                .get(*v as usize)
                .map(String::as_str)
                .unwrap_or("Unassigned"),
        )
        .show_ui(ui, |ui| {
            if unmapped {
                ui.selectable_value(v, 255, "Unassigned");
            }
            for (i, n) in names.iter().enumerate() {
                ui.selectable_value(v, i as u16, format!("{i}: {n}"));
            }
        });
}
impl Studio {
    fn draw_app(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .exact_height(58.)
            .frame(
                egui::Frame::none()
                    .fill(ui_skin::chrome_fill(self.dark))
                    .inner_margin(egui::Margin::symmetric(18., 7.))
                    .stroke(Stroke::new(1_f32, ui_skin::edge(self.dark))),
            )
            .show(ctx, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::none()
                    .fill(ui_skin::chrome_fill(self.dark))
                    .inner_margin(egui::Margin::symmetric(12., 4.)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.worker.is_some()
                        || self.db_worker.is_some()
                        || self.db_load.is_some()
                        || self.coverage_worker.is_some()
                    {
                        ui.spinner();
                    }
                    if self.worker.is_none()
                        && self.db_worker.is_none()
                        && self.db_load.is_none()
                        && self.coverage_worker.is_none()
                    {
                        ui_skin::glyph(
                            ui,
                            if self.status.starts_with("Error") {
                                "alert"
                            } else {
                                "info"
                            },
                            15.,
                            ui_skin::muted(self.dark),
                        );
                    }
                    ui.add(egui::Label::new(RichText::new(&self.status).small()).truncate())
                        .on_hover_text(&self.status);
                });
            });
        egui::SidePanel::left("left")
            .resizable(false)
            .exact_width(if ctx.screen_rect().width() >= 1250. {
                216.
            } else {
                192.
            })
            .frame(
                egui::Frame::none()
                    .fill(ui_skin::chrome_fill(self.dark))
                    .inner_margin(egui::Margin::symmetric(12., 6.))
                    .stroke(Stroke::new(1_f32, ui_skin::edge(self.dark))),
            )
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(ui_skin::workspace_fill(self.dark))
                    .inner_margin(egui::Margin::symmetric(
                        if matches!(self.tab, 3 | 4) { 9. } else { 18. },
                        12.,
                    )),
            )
            .show(ctx, |ui| match self.tab {
                3 => self.designer(ui),
                4 => self.library(ui),
                _ => {
                    egui::ScrollArea::vertical()
                        .id_salt(("page", self.tab))
                        .show(ui, |ui| match self.tab {
                            0 => self.home(ui),
                            1 => self.contexts(ui, false),
                            2 => self.contexts(ui, true),
                            5 => self.appearance(ui),
                            6 => self.device(ui),
                            7 => self.backup(ui),
                            8 => self.settings(ui),
                            9 => {
                                heading(
                                    ui,
                                    "Advanced Tools",
                                    "Profile files and technical utilities.",
                                );
                                self.advanced(ui);
                            }
                            10 => self.sync_review(ui),
                            _ => {}
                        });
                }
            });
        self.hybrid_preview_window(ctx);
        self.simulation_window(ctx);
        self.command_manager_window(ctx);
        if let Some(record) = self.record_details.clone() {
            let mut open = true;
            egui::Window::new(format!(
                "{} record — {}",
                match record["kind"].as_str() { Some("mqtt") => "MQTT", Some("hid") => "HID", Some("udp") => "UDP", Some("ble") => "BLE", _ => "IR" },
                record["name"].as_str().unwrap_or("Command")
            ))
            .open(&mut open)
            .default_width(620.)
            .vscroll(true)
            .show(ctx, |ui| {
                if let Some(raw) = record["timings_us"].as_array() {
                    let wave: Vec<u32> = raw
                        .iter()
                        .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                        .collect();
                    let total: u64 = wave.iter().map(|x| *x as u64).sum();
                    if wave.len() == raw.len() && total > 0 {
                        ui.label(format!(
                            "Stored envelope · {} Hz · {} segments · {:.2} ms",
                            record["carrier_hz"],
                            wave.len(),
                            total as f64 / 1000.
                        ));
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width().max(100.), 110.),
                            Sense::hover(),
                        );
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, 3., Color32::from_rgb(18, 24, 33));
                        let (hi, lo) = (rect.top() + 20., rect.bottom() - 26.);
                        let mut x = rect.left() + 8.;
                        let span = rect.width() - 16.;
                        for (i, d) in wave.iter().enumerate() {
                            let y = if i % 2 == 0 { hi } else { lo };
                            let x2 = x + span * (*d as f32 / total as f32);
                            if i > 0 {
                                painter.line_segment(
                                    [
                                        egui::pos2(x, if i % 2 == 0 { lo } else { hi }),
                                        egui::pos2(x, y),
                                    ],
                                    Stroke::new(1_f32, IRIS),
                                );
                            }
                            painter.line_segment(
                                [egui::pos2(x, y), egui::pos2(x2, y)],
                                Stroke::new(1_f32, IRIS),
                            );
                            x = x2;
                        }
                    }
                }
                match encode(&record) {
                    Ok((kind, b)) => {
                        ui.label(format!(
                            "Transferable route {kind} · {} encoded bytes (hardware unverified)",
                            b.len()
                        ));
                    }
                    Err(e) => {
                        ui.colored_label(Color32::YELLOW, e);
                    }
                }
                let text = serde_json::to_string_pretty(&record).unwrap_or_default();
                if ui.button("Copy JSON").clicked() {
                    ui.ctx().copy_text(text.clone());
                }
                egui::ScrollArea::vertical()
                    .max_height(270.)
                    .show(ui, |ui| {
                        ui.monospace(text);
                    });
            });
            if !open {
                self.record_details = None;
            }
        }
        if !self.catalog_report.is_empty() {
            let mut open = true;
            egui::Window::new("Catalog coverage summary")
                .open(&mut open)
                .default_width(550.)
                .vscroll(true)
                .show(ctx, |ui| {
                    if ui.button("Copy report").clicked() {
                        ui.ctx().copy_text(self.catalog_report.clone());
                    }
                    ui.monospace(&self.catalog_report);
                });
            if !open {
                self.catalog_report.clear();
            }
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll(ctx);
        self.poll_catalog(ctx);
        self.draw_app(ctx);
        self.persist();
    }
}
/// Read-only local preview; uses the exact project which will be created.
fn hybrid_overview(ui: &mut egui::Ui, plan: &hybrid_layout::Plan) {
    let p = &plan.project;
    ui.label(format!("{} commands · {} / {} bytes", plan.coverage.commands, plan.coverage.bytes, layout::MAX));
    if plan.coverage.aliases > 0 {
        ui.weak("Identical command payloads share a control; all aliases are retained in Manage commands.");
    }
    if let Ok(info) = layout::base_info(&p.base) {
        ui.horizontal_wrapped(|ui| {
            for (n, key) in KEYS.iter().enumerate() {
                if let Some(name) = info.names.get(p.base[40 + n] as usize) {
                    ui.label(format!("{key}: {name}"));
                }
            }
        });
        // Show the real page geometry in miniature with the existing
        // Graphite & Iris palette and the hardware's protected chrome.
        egui::ScrollArea::horizontal().id_salt("hybrid-page-preview").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                for page in &p.pages {
                    ui.vertical(|ui| {
                        ui.label(&page.name);
                        profile_thumbnail(ui, p, page);
                    });
                }
            });
        });
    }
    ui.weak("All selected distinct commands are covered. Review or edit in Remote Designer before syncing.");
}
fn paint_profile_icon(project: &Project, p: &egui::Painter, id: u16, r: Rect, fg: Color32) {
        if (1..=12).contains(&id) {
            let offset = (id as usize - 1) * 392;
            let a = &MASKS[offset..offset + 392];
            let d = r.width() / 28.;
            for y in 0..28 {
                for x in 0..28 {
                    let b = a[y * 14 + x / 2];
                    let alpha = if x % 2 == 0 { b >> 4 } else { b & 15 };
                    if alpha != 0 {
                        p.rect_filled(
                            Rect::from_min_size(
                                r.min + Vec2::new(x as f32 * d, y as f32 * d),
                                Vec2::splat(d + 0.25),
                            ),
                            0.,
                            Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), alpha * 17),
                        );
                    }
                }
            }
        } else if id >= 0x8000 {
            if let Some(a) = project.icons.get((id - 0x8000) as usize) {
                let (w, h) = (a.w as usize, a.h as usize);
                let d = (r.width() / w as f32).min(r.height() / h as f32);
                for y in 0..h {
                    for x in 0..w {
                        let n = 2 * (y * w + x);
                        if !a.mask
                            || a.data[2 * w * h + y * w.div_ceil(8) + x / 8] & (0x80 >> (x % 8))
                                != 0
                        {
                            p.rect_filled(
                                Rect::from_min_size(
                                    r.min + Vec2::new(x as f32 * d, y as f32 * d),
                                    Vec2::splat(d + 0.25),
                                ),
                                0.,
                                rgb(u16::from_le_bytes([a.data[n], a.data[n + 1]])),
                            );
                        }
                    }
                }
            }
        }
}
/// Miniature stored layout. The wallpaper is installed independently.
fn profile_thumbnail(ui: &mut egui::Ui, p: &Project, page: &Page) {
    let scale = 0.50;
    let (r, _) = ui.allocate_exact_size(Vec2::new(240. * scale, 320. * scale), Sense::hover());
    if !ui.is_rect_visible(r) { return; }
    let paint = ui.painter_at(r);
    paint.rect_filled(r, 3., Color32::from_rgb(15, 18, 24));
    let at = |x: f32, y: f32| r.min + Vec2::new(x * scale, y * scale);
    paint.rect_filled(Rect::from_min_max(r.min, at(240., 24.)), 0., SURFACE);
    paint.rect_filled(Rect::from_min_max(at(0., 288.), r.max), 0., SURFACE);
    paint.with_clip_rect(Rect::from_min_max(r.min, at(240.,24.))).text(at(5.,12.),Align2::LEFT_CENTER,&p.name,FontId::proportional(7.),TEXT);
    paint.text(at(120.,304.),Align2::CENTER_CENTER,"Home    Prev    Next    All",FontId::proportional(7.),TEXT);
    for interactive in [false,true] {
        for w in page.widgets.iter().filter(|w| w.interactive()==interactive) {
            let area = Rect::from_min_size(at(w.x as f32*8.,24.+w.y as f32*8.),Vec2::new(w.w as f32*8.*scale,w.h as f32*8.*scale));
            let painter = paint.with_clip_rect(area);
            painter.rect_filled(area,0.,rgb(w.bg));
            if interactive { painter.rect_stroke(area,0.,Stroke::new(0.6,rgb(w.edge))); }
            if w.kind==5 {
                painter.line_segment([area.left_center(),area.right_center()],Stroke::new(0.6,rgb(w.edge)));
                continue;
            }
            let label = match w.kind {
                6=>if w.label.is_empty() {"--%".into()} else {format!("{}: --%",w.label)},
                7=>if w.label.is_empty() {"Offline".into()} else {format!("{}: Offline",w.label)},
                10 if w.label.is_empty() && w.icon==0=>"Touchpad".into(),
                _=>w.label.clone(),
            };
            let fg=rgb(w.fg);
            let font=FontId::proportional([6.5,8.5,9.5,13.][w.font.min(3) as usize]);
            let mut center=area.center();
            if w.icon!=0 {
                let size=(area.height()-if label.is_empty(){2.}else{9.}).min(area.width()-2.).min(14.).max(0.);
                if size>=3. {
                    let point=if label.is_empty(){center}else{egui::pos2(center.x,area.top()+size/2.+1.)};
                    paint_profile_icon(p,&painter,w.icon,Rect::from_center_size(point,Vec2::splat(size)),fg);
                    if !label.is_empty(){center.y=area.bottom()-4.;}
                }
            }
            if !label.is_empty() {
                painter.text(center,Align2::CENTER_CENTER,label,font,fg);
            }
        }
    }
}
fn change_rows_ui(ui: &mut egui::Ui, changes: &[profile_review::Change]) {
    let unchanged=changes.iter().filter(|r|r.status=="Unchanged").count();
    if changes.is_empty() {
        ui.weak("No entries.");
        return;
    }
    ui.weak(format!("{} changed · {unchanged} unchanged",changes.len()-unchanged));
    for row in changes.iter().filter(|r|r.status!="Unchanged") {
        ui.separator();
        ui.label(RichText::new(format!("{} — {}",row.item,row.status)).strong());
        ui.columns(2,|cols|{
            cols[0].weak("Saved remote");
            cols[0].label(row.before.as_deref().unwrap_or("—"));
            cols[1].weak("Proposed");
            cols[1].label(row.after.as_deref().unwrap_or("—"));
        });
    }
}
fn profile_details_ui(ui: &mut egui::Ui, details: &profile_review::Details) {
    let old=details.installed.as_ref();
    let next=&details.proposed;
    ui.label(format!("Package size: {} → {} bytes · commands: {} → {} · pages: {} → {}",
        old.map_or(0,|p|p.bytes),next.bytes,
        old.map_or(0,|p|p.commands),next.commands,
        old.map_or(0,|p|p.project.pages.len()),next.project.pages.len()));
    if old.is_some_and(|p|p.legacy)||next.legacy {
        ui.weak("Legacy PDP2/PDP3 screens are represented as reconstructed grids; original package bytes remain the authority for installation.");
    }
    let changed=details.pages.iter().filter(|p|p.change.status!="Unchanged").count();
    egui::CollapsingHeader::new(format!("Touchscreen pages ({changed} changed)")).default_open(changed>0).show(ui,|ui|{
        ui.weak("Compare pages by navigation order. Previews show the stored layout without the independently installed wallpaper.");
        change_rows_ui(ui,&[details.profile_name.clone(),details.kind.clone(),details.initial.clone(),details.icons.clone()]);
        for page in &details.pages {
            ui.push_id(("page-diff",page.slot),|ui|{
                let title=page.change.after.as_deref().or(page.change.before.as_deref()).unwrap_or("Page");
                egui::CollapsingHeader::new(format!("Page {} · {title} — {}",page.slot+1,page.change.status))
                    .default_open(page.slot==0 && page.change.status!="Unchanged").show(ui,|ui|{
                    ui.horizontal_top(|ui|{
                        ui.vertical(|ui|{
                            ui.strong("Saved remote");
                            if let Some((p,pg))=old.and_then(|s|s.project.pages.get(page.slot).map(|pg|(&s.project,pg))) {
                                profile_thumbnail(ui,p,pg);
                            } else { ui.weak("No page"); }
                        });
                        ui.vertical(|ui|{
                            ui.strong("Proposed");
                            if let Some(pg)=next.project.pages.get(page.slot) {
                                profile_thumbnail(ui,&next.project,pg);
                            } else { ui.weak("Page removed"); }
                        });
                    });
                    change_rows_ui(ui,&page.widgets);
                });
            });
        }
    });
    let n=details.commands.iter().filter(|c|c.status!="Unchanged").count();
    egui::CollapsingHeader::new(format!("Command records ({n} changed)")).show(ui,|ui|{
        ui.weak("Signal fingerprints distinguish same-named commands with different payloads. A changed position is reported even when a command has been moved.");
        change_rows_ui(ui,&details.commands);
    });
    let n=details.navigation.iter().filter(|c|c.status!="Unchanged").count();
    egui::CollapsingHeader::new(format!("Legacy navigation ({n} changed)")).show(ui,|ui|change_rows_ui(ui,&details.navigation));
    if !details.start.is_empty() || !details.stop.is_empty(){
        let n=details.start.iter().chain(&details.stop).filter(|c|c.status!="Unchanged").count();
        egui::CollapsingHeader::new(format!("Activity sequences ({n} changed)")).default_open(n>0).show(ui,|ui|{
            ui.strong("Start sequence");change_rows_ui(ui,&details.start);
            ui.separator();
            ui.strong("Stop sequence");change_rows_ui(ui,&details.stop);
        });
    }
}
fn iris_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(73, 52, 115)
    } else {
        Color32::from_rgb(220, 209, 245)
    }
}
fn library_short_text(s: &str, max_chars: usize) -> String {
    let mut chars=s.chars();
    let mut value:String=chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { value.push('…'); }
    value
}
fn library_device_icon(brand: &str, model: &str, category: &str, source: &str) -> &'static str {
    let cat = discovery::category(category).to_ascii_lowercase();
    // Prefer the semantic equipment icon over transport when category is known.
    match cat.as_str() {
        "tvs" | "projectors" => "tv",
        "soundbars" | "av receivers" | "receivers" | "processors" | "cd" => "speaker",
        "media players" | "blu-ray" | "dvd" | "vcrs" => "film",
        "game consoles" => "game",
        _ => {
            let icon = ui_skin::context_icon(brand, model, false);
            if icon == "remote" && discovery::is_hid_catalog(source, category) { "bluetooth" } else if icon == "remote" && discovery::is_mqtt_catalog(source, category) { "wifi" } else { icon }
        }
    }
}
fn library_transport_label(source: &str, category: &str) -> &'static str {
    if source == "synthetic-demo" { "Demo" }
    else if discovery::is_hid_catalog(source, category) { "BLE HID" }
    else if discovery::is_mqtt_catalog(source, category) { "MQTT" }
    else { "IR catalog" }
}
/// Fixed-height virtual rows. Clip very long database metadata; preserve
/// exact names, source and category in the tooltip and selected detail.
fn library_device_card(ui: &mut egui::Ui, brand: &str, model: &str, category: &str,
    source: &str, detail: &str, selected: bool, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let dark = ui.visuals().dark_mode;
        let (r, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 65.), Sense::click());
        let title = format!("{brand} {model}");
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, selected, &title));
        if ui.is_rect_visible(r) {
            let p=ui.painter_at(r);
            let fill=if selected {ui_skin::selected_fill(dark)} else if response.hovered() && enabled {
                ui.visuals().widgets.hovered.bg_fill
            } else {ui_skin::card_fill(dark)};
            p.rect_filled(r, 7., fill);
            p.rect_stroke(r, 7., Stroke::new(1., if selected || response.has_focus() {
                ui_skin::accent(dark)
            } else {ui_skin::edge(dark)}));
            ui_skin::paint(&p, library_device_icon(brand,model,category,source),
                Rect::from_center_size(r.left_center()+Vec2::new(21.,0.),Vec2::splat(23.)),
                if enabled {ui_skin::accent(dark)} else {ui_skin::muted(dark)});
            // The complete strings are always available by hovering, even
            // when an imported database supplied a very long model ID.
            let clip=Rect::from_min_max(r.min+Vec2::new(40.,4.), r.max-Vec2::new(8.,3.));
            let p=p.with_clip_rect(clip);
            let x=r.left()+43.;
            p.text(egui::pos2(x,r.top()+12.),Align2::LEFT_CENTER,brand,FontId::proportional(13.),ui.visuals().strong_text_color());
            p.text(egui::pos2(x,r.top()+30.),Align2::LEFT_CENTER,model,FontId::proportional(14.),ui.visuals().text_color());
            p.text(egui::pos2(x,r.top()+48.),Align2::LEFT_CENTER,
                format!("{} · {detail}",library_transport_label(source,category)),FontId::proportional(11.),ui_skin::muted(dark));
        }
        response.on_hover_text(format!("{title}
{}
{detail}", discovery::source_label(source))).clicked()
    }).inner && enabled
}

fn heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(29.).strong());
    ui.label(
        RichText::new(subtitle)
            .color(ui_skin::muted(ui.visuals().dark_mode))
            .size(14.),
    );
    ui.add_space(15.);
}
fn panel(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(ui_skin::card_fill(ui.visuals().dark_mode))
        .rounding(9.)
        .stroke(Stroke::new(1_f32, ui_skin::edge(ui.visuals().dark_mode)))
        .inner_margin(14.)
        .show(ui, f);
}

fn device_panel(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) {
    panel(ui, |ui| {
        ui.set_min_width(ui.available_width());
        f(ui);
    });
}
fn mutation(c: &mut Client, message: String) -> Worker {
    Worker::Mutation(message, device::inspect(c))
}

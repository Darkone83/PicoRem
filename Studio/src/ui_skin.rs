//! Native egui presentation. Icons originate in the approved PicoRem UI Review
//! mockup, not from platform-dependent font glyphs or a network service.
use eframe::egui::{self, Color32, FontId, Rect, RichText, Sense, Stroke, Vec2};
use picorem_studio::{layout, protocol::Entry};
pub const NAMES: [&str; 48] = [
    "home",
    "tv",
    "activities",
    "settings",
    "left",
    "right",
    "up",
    "down",
    "back",
    "search",
    "plus",
    "check",
    "battery",
    "wifi",
    "bluetooth",
    "sun",
    "palette",
    "power",
    "info",
    "sliders",
    "lock",
    "film",
    "music",
    "game",
    "speaker",
    "input",
    "menu",
    "mute",
    "play",
    "pause",
    "skip",
    "sync",
    "usb",
    "remote",
    "grid",
    "download",
    "upload",
    "image",
    "folder",
    "edit",
    "trash",
    "bolt",
    "clock",
    "more",
    "close",
    "alert",
    "spark",
    "brand",
];
const ATLAS: &[u8] = include_bytes!("../assets/studio/mockup-icons.png");
pub fn accent(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(181, 161, 248)
    } else {
        Color32::from_rgb(91, 59, 166)
    }
}
pub fn primary_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(181, 161, 248)
    } else {
        Color32::from_rgb(92, 59, 165)
    }
}
pub fn primary_ink(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(25, 20, 40)
    } else {
        Color32::WHITE
    }
}
pub fn card_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(26, 30, 38)
    } else {
        Color32::WHITE
    }
}
pub fn chrome_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(23, 27, 35)
    } else {
        Color32::from_rgb(248, 246, 251)
    }
}
pub fn workspace_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(18, 21, 27)
    } else {
        Color32::from_rgb(240, 238, 244)
    }
}
pub fn edge(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(53, 59, 72)
    } else {
        Color32::from_rgb(210, 205, 223)
    }
}
pub fn muted(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(167, 174, 190)
    } else {
        Color32::from_rgb(92, 86, 110)
    }
}
pub fn good(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(139, 222, 181)
    } else {
        Color32::from_rgb(28, 110, 77)
    }
}
pub fn warning(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(241, 191, 128)
    } else {
        Color32::from_rgb(136, 78, 13)
    }
}
pub fn selected_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(57, 46, 89)
    } else {
        Color32::from_rgb(228, 220, 249)
    }
}
fn atlas(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("picorem-studio-mockup-icon-atlas");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let decoded = image::load_from_memory_with_format(ATLAS, image::ImageFormat::Png)
        .expect("embedded Studio icon atlas")
        .to_rgba8();
    let t = ctx.load_texture(
        "Studio mockup icons",
        egui::ColorImage::from_rgba_unmultiplied([384, 288], decoded.as_raw()),
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}
fn uv(name: &str) -> Rect {
    let i = NAMES.iter().position(|&s| s == name).unwrap_or(18);
    // Half texel inset keeps bilinear interpolation inside the tile.
    Rect::from_min_max(
        egui::pos2(
            ((i % 8) * 48) as f32 / 384. + 0.5 / 384.,
            ((i / 8) * 48) as f32 / 288. + 0.5 / 288.,
        ),
        egui::pos2(
            ((i % 8 + 1) * 48) as f32 / 384. - 0.5 / 384.,
            ((i / 8 + 1) * 48) as f32 / 288. - 0.5 / 288.,
        ),
    )
}
pub fn paint(p: &egui::Painter, name: &str, rect: Rect, tint: Color32) {
    p.image(atlas(p.ctx()).id(), rect, uv(name), tint);
}
pub fn image(ui: &egui::Ui, name: &str, size: f32, tint: Color32) -> egui::Image<'static> {
    egui::Image::new((atlas(ui.ctx()).id(), Vec2::splat(size)))
        .uv(uv(name))
        .tint(tint)
}
pub fn button<'a>(
    ui: &egui::Ui,
    name: &str,
    label: impl Into<egui::WidgetText>,
) -> egui::Button<'a> {
    egui::Button::image_and_text(image(ui, name, 17., ui.visuals().text_color()), label)
}
pub fn primary<'a>(ui: &egui::Ui, name: &str, label: &str) -> egui::Button<'a> {
    let dark = ui.visuals().dark_mode;
    egui::Button::image_and_text(
        image(ui, name, 18., primary_ink(dark)),
        RichText::new(label).strong().color(primary_ink(dark)),
    )
    .fill(primary_fill(dark))
    .stroke(Stroke::NONE)
    .min_size(Vec2::new(124., 34.))
}
pub fn glyph(ui: &mut egui::Ui, name: &str, size: f32, tint: Color32) {
    ui.add(image(ui, name, size, tint));
}
pub fn icon_tile(ui: &mut egui::Ui, name: &str, size: f32) {
    let dark = ui.visuals().dark_mode;
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(
        r,
        8.,
        if dark {
            Color32::from_rgb(34, 39, 50)
        } else {
            Color32::from_rgb(235, 230, 247)
        },
    );
    paint(
        ui.painter(),
        name,
        Rect::from_center_size(r.center(), Vec2::splat(size * 0.56)),
        accent(dark),
    );
}
pub fn nav(ui: &mut egui::Ui, name: &str, label: &str, selected: bool) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let (r, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 37.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            r,
            7.,
            if selected {
                selected_fill(dark)
            } else {
                ui.visuals().widgets.hovered.bg_fill
            },
        );
    }
    if selected {
        ui.painter().rect_filled(
            Rect::from_min_size(r.min + Vec2::new(0., 5.), Vec2::new(3., 27.)),
            2.,
            accent(dark),
        );
    }
    if response.has_focus() {
        ui.painter()
            .rect_stroke(r, 7., Stroke::new(1_f32, accent(dark)));
    }
    paint(
        ui.painter(),
        name,
        Rect::from_center_size(r.left_center() + Vec2::new(21., 0.), Vec2::splat(20.)),
        if selected { accent(dark) } else { muted(dark) },
    );
    ui.painter().text(
        r.left_center() + Vec2::new(38., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        if selected {
            ui.visuals().strong_text_color()
        } else {
            muted(dark)
        },
    );
    response
}
pub fn divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.), Sense::hover());
    ui.painter().line_segment(
        [r.left_center(), r.right_center()],
        Stroke::new(1_f32, edge(ui.visuals().dark_mode)),
    );
}
pub fn section(ui: &mut egui::Ui, icon: &str, title: &str) {
    ui.horizontal(|ui| {
        glyph(ui, icon, 19., accent(ui.visuals().dark_mode));
        ui.label(RichText::new(title).size(16.).strong());
    });
}
pub fn context_icon(name: &str, description: &str, activity: bool) -> &'static str {
    let s = format!("{name} {description}").to_lowercase();
    if s.contains("movie") || s.contains("cinema") || s.contains("stream") || s.contains("apple tv")
    {
        "film"
    } else if s.contains("music")
        || s.contains("audio")
        || s.contains("soundbar")
        || s.contains("speaker")
    {
        "speaker"
    } else if s.contains("game") || s.contains("console") || s.contains("xbox") {
        "game"
    } else if s.contains("tv") || s.contains("television") || s.contains("display") {
        "tv"
    } else if activity {
        "activities"
    } else {
        "remote"
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileState {
    Draft,
    Local,
    Match,
    Changed,
    New,
}
impl ProfileState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Local => "Local profile",
            Self::Match => "Matches remote",
            Self::Changed => "Review changes",
            Self::New => "Not installed",
        }
    }
    pub fn tint(self, dark: bool) -> Color32 {
        match self {
            Self::Match => good(dark),
            Self::Changed | Self::Draft => warning(dark),
            Self::New => accent(dark),
            Self::Local => muted(dark),
        }
    }
}
/// UI-only summary of the last authoritative directory snapshot. No probe,
/// upload or fabricated device status; identity + CRC + length must match.
pub fn profile_state(project: &layout::Project, directory: Option<&[Entry]>) -> ProfileState {
    let Ok(bytes) = project.compile() else {
        return ProfileState::Draft;
    };
    let Some(entries) = directory else {
        return ProfileState::Local;
    };
    let Ok(info) = layout::base_info(&project.base) else {
        return ProfileState::Draft;
    };
    let identity = &project.base[info.ext + 4..info.ext + 20];
    match entries.iter().find(|e| e.identity.as_slice() == identity) {
        None => ProfileState::New,
        Some(e) if e.size as usize == bytes.len() && e.crc == crc32fast::hash(&bytes) => {
            ProfileState::Match
        }
        Some(_) => ProfileState::Changed,
    }
}
pub fn theme_swatch(
    ui: &mut egui::Ui,
    label: &str,
    color: Color32,
    selected: bool,
    width: f32,
) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    let (r, response) = ui.allocate_exact_size(Vec2::new(width.max(100.), 64.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let fill = if selected {
        selected_fill(dark)
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    ui.painter().rect_filled(r, 8., fill);
    ui.painter().rect_stroke(
        r,
        8.,
        Stroke::new(
            1_f32,
            if selected || response.has_focus() {
                accent(dark)
            } else {
                edge(dark)
            },
        ),
    );
    ui.painter()
        .circle_filled(r.left_center() + Vec2::new(21., 0.), 12., color);
    ui.painter().text(
        r.left_center() + Vec2::new(39., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.),
        ui.visuals().text_color(),
    );
    response
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atlas_matches_mockup_and_all_uvs_are_distinct() {
        let im = image::load_from_memory(ATLAS).unwrap().to_rgba8();
        assert_eq!(im.dimensions(), (384, 288));
        let mut seen = std::collections::HashSet::new();
        for (i, name) in NAMES.iter().enumerate() {
            let r = uv(name);
            assert!(r.min.x >= 0. && r.min.y >= 0. && r.max.x <= 1. && r.max.y <= 1.);
            assert!(seen.insert((r.min.x.to_bits(), r.min.y.to_bits())));
            assert!((0..48).any(|y| (0..48)
                .any(|x| im.get_pixel((i % 8 * 48 + x) as u32, (i / 8 * 48 + y) as u32)[3] > 128)));
        }
    }
    #[test]
    fn directory_status_never_claims_match_for_stale_or_missing_bytes() {
        let p = layout::Project::from_base(
            &layout::make_base("Test", &[("Power".into(), 0, vec![1])]).unwrap(),
        )
        .unwrap();
        assert_eq!(profile_state(&p, None), ProfileState::Local);
        assert_eq!(profile_state(&p, Some(&[])), ProfileState::New);
        let b = p.compile().unwrap();
        let i = layout::base_info(&p.base).unwrap();
        let e = Entry {
            slot: 0,
            kind: 0,
            count: 1,
            generation: 1,
            crc: crc32fast::hash(&b),
            size: b.len() as u32,
            identity: p.base[i.ext + 4..i.ext + 20].try_into().unwrap(),
            name: p.name.clone(),
            active: true,
        };
        assert_eq!(
            profile_state(&p, Some(std::slice::from_ref(&e))),
            ProfileState::Match
        );
        let mut changed = p;
        changed.pages[0].widgets[0].label = "Other".into();
        assert_eq!(profile_state(&changed, Some(&[e])), ProfileState::Changed);
        assert_eq!(
            profile_state(&layout::Project::default(), None),
            ProfileState::Draft
        );
    }
}

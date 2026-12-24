//! Automatic, local-only PDP4 layouts. Physical keypad commands take
//! precedence; every remaining distinct executable signal gets exactly
//! one touchscreen binding. No protocol, catalog or firmware changes.
use crate::{
    catalog::{self, Model},
    layout::{self, Page, Project, Widget, KEYS},
    studio_tools, u16le, Result,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    Buttons,
    Gesture,
}
impl Navigation {
    pub fn for_device(description: &str) -> Self {
        let text = normalized(description);
        if text.contains("appletv") || text.contains("siriremote") {
            Self::Gesture
        } else {
            Self::Buttons
        }
    }
    pub fn for_project(p: &Project) -> Self {
        if p.pages.iter().any(|page| page.widgets.iter().any(|w| w.kind == 10)) {
            Self::Gesture
        } else {
            Self::for_device(&p.name)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Primary,
    Audio,
    Display,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub commands: usize,
    pub physical_keys: usize,
    pub physical: usize,
    pub touchscreen: usize,
    pub aliases: usize,
    pub pages: usize,
    pub bytes: usize,
}
impl Coverage {
    pub fn summary(&self) -> String {
        let aliases = if self.aliases == 0 {
            String::new()
        } else {
            format!(" · {} identical signal aliases", self.aliases)
        };
        format!(
            "{} physical keys · {} touchscreen commands · {} pages{aliases}",
            self.physical_keys, self.touchscreen, self.pages
        )
    }
}
#[derive(Clone)]
pub struct Plan {
    pub project: Project,
    pub coverage: Coverage,
}

fn normalized(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '-')
        .collect()
}
fn source_label(name: &str) -> &str {
    if let Some((base, suffix)) = name.rsplit_once(" (") {
        if suffix.strip_suffix(')').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 2) {
            return base;
        }
    }
    name
}
fn matches(label: &str, name: &str) -> bool {
    studio_tools::matches_control(label, source_label(name))
}
type Signal = (u16, Vec<u8>);
fn signals(p: &Project) -> Result<Vec<Signal>> {
    let info = layout::base_info(&p.base)?;
    Ok(info
        .offsets
        .iter()
        .zip(&info.routes)
        .map(|(&pos, &route)| {
            let n = u16le(&p.base, pos + 24) as usize;
            (route, p.base[pos + 28..pos + 28 + n].to_vec())
        })
        .collect())
}
/// Match the keypad and legacy navigation fields without arbitrarily
/// selecting among distinct candidates. make_base appends "(2)" to repeated
/// command labels; that suffix must not hide an ambiguous mapping.
pub fn fill_missing(p: &mut Project) -> Result<usize> {
    let info = layout::base_info(&p.base)?;
    let payloads = signals(p)?;
    let mut changed = 0;
    for (label, pos) in KEYS.into_iter().enumerate().map(|(n, k)| (k, 40 + n))
        .chain(["Up", "Left", "OK", "Right", "Down"].into_iter()
            .enumerate().map(|(n, k)| (k, info.ext + 24 + n))) {
        if p.base[pos] != 255 { continue; }
        let mut unique = BTreeMap::new();
        for (n, name) in info.names.iter().enumerate() {
            if info.routes[n] != 3 && matches(label, name) {
                unique.entry(&payloads[n]).or_insert(n as u8);
            }
        }
        if unique.len() == 1 {
            p.base[pos] = *unique.values().next().unwrap();
            changed += 1;
        }
    }
    Ok(changed)
}
fn representatives(p: &Project) -> Result<Vec<usize>> {
    let mut seen = BTreeMap::new();
    Ok(signals(p)?
        .into_iter()
        .enumerate()
        .map(|(i, s)| *seen.entry(s).or_insert(i))
        .collect())
}
/// Provenance for regenerated activities. Match actual signal bytes, not
/// display names (which may have been renamed or disambiguated on merge).
/// Primary wins if two roles share an identical signal.
pub fn activity_origins(
    p: &Project,
    sources: &[(&Project, Origin)],
) -> Result<Vec<Origin>> {
    let mut by_signal = BTreeMap::new();
    for (source, origin) in sources {
        for signal in signals(source)? {
            by_signal.entry(signal).or_insert(*origin);
        }
    }
    Ok(signals(p)?
        .iter()
        .map(|signal| by_signal.get(signal).copied().unwrap_or(Origin::Primary))
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Navigation,
    Playback,
    Audio,
    Inputs,
    Channels,
    Picture,
    System,
    Extra,
    AudioDevice,
    DisplayDevice,
}
impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Playback => "Playback",
            Self::Audio => "Sound",
            Self::Inputs => "Inputs",
            Self::Channels => "Channels",
            Self::Picture => "Picture",
            Self::System => "Menu & settings",
            Self::Extra => "More controls",
            Self::AudioDevice => "Audio device",
            Self::DisplayDevice => "Display device",
        }
    }
}
fn group(name: &str, origin: Origin) -> Group {
    match origin {
        Origin::Audio => return Group::AudioDevice,
        Origin::Display => return Group::DisplayDevice,
        Origin::Primary => {}
    }
    let n = normalized(source_label(name));
    let has = |parts: &[&str]| parts.iter().any(|part| n.contains(*part));
    if ["Up", "Down", "Left", "Right", "OK", "Back", "Home"].iter().any(|k| matches(k, name))
        || has(&["menu", "guide", "cursor", "arrow", "exit", "select", "return", "info"])
    {
        Group::Navigation
    } else if matches("Play", name)
        || has(&["play", "pause", "stop", "rewind", "fastforward", "skip", "previous", "nexttrack", "record", "eject", "transport", "chapter"])
    {
        Group::Playback
    } else if has(&["volume", "vol+", "vol-", "mute", "sound", "audio", "bass", "treble", "surround", "speaker", "balance"])
    {
        Group::Audio
    } else if matches("Input", name) || has(&["hdmi", "input", "source", "component", "aux", "av1", "av2", "tuner"])
    {
        Group::Inputs
    } else if has(&["channel", "chan", "ch+", "ch-", "favorite", "favourite", "program", "lastch", "recall"])
        || KEYS.iter().filter(|k| k.len() == 1).any(|k| matches(k, name))
    {
        Group::Channels
    } else if has(&["picture", "aspect", "zoom", "brightness", "contrast", "color", "colour", "screen", "display", "subtitle", "caption"])
    {
        Group::Picture
    } else if has(&["power", "sleep", "setup", "setting", "option", "timer", "service", "reset", "red", "green", "yellow", "blue"])
    {
        Group::System
    } else {
        Group::Extra
    }
}

/// Presentation-only grouping shared by the library and the layout planner.
pub fn catalog_command_group(name: &str) -> &'static str {
    group(name, Origin::Primary).name()
}

fn readable(name: &str) -> String {
    // Bound known aliases to familiar, compact captions. For unknown
    // commands keep the actual source name (with only KEY_ decoration removed).
    for k in KEYS.into_iter().chain(["Up", "Down", "Left", "Right", "OK", "Back", "Home", "Mute", "Input"]) {
        if matches(k, name) {
            return k.to_owned();
        }
    }
    let n = normalized(name);
    let caption = match n.as_str() {
        "playpause" | "keyplaypause" => "Play/Pause",
        "keyplay" | "play" => "Play",
        "keypause" | "pause" => "Pause",
        "keystop" | "stop" => "Stop",
        "keyrewind" | "rewind" => "Rewind",
        "keyfastforward" | "fastforward" => "Fast Fwd",
        "keymenu" | "menu" => "Menu",
        "keyinfo" | "info" => "Info",
        "keyguide" | "guide" => "Guide",
        _ => "",
    };
    if !caption.is_empty() {
        return caption.to_owned();
    }
    let name = if name.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("key_")) {
        &name[4..]
    } else {
        name
    };
    let result = name.replace('_', " ");
    if result.trim().is_empty() { "Command".into() } else { result }
}
fn compact(text: &str, limit: usize) -> String {
    // ASCII profile labels are already bounded. Preserve the suffix of a
    // long name (HDMI numbers, discrete states, etc.), rather than prefix-only clipping.
    if text.len() <= limit {
        return text.to_owned();
    }
    let left = (limit - 1) / 2;
    let right = limit - left - 1;
    format!("{}~{}", &text[..left], &text[text.len() - right..])
}
fn unique_caption(text: &str, limit: usize, used: &mut BTreeSet<String>) -> String {
    let short = compact(text, limit);
    if used.insert(short.to_ascii_lowercase()) {
        return short;
    }
    for n in 2..=128 {
        let suffix = format!("#{n}");
        let next = format!("{}{}", compact(text, limit - suffix.len()), suffix);
        if used.insert(next.to_ascii_lowercase()) {
            return next;
        }
    }
    unreachable!("128 command/widget limit")
}
// Only use icons already understood by the firmware. Playback and sound
// use their existing category icons, not invented play/pause glyph IDs.
// Assign using the source command rather than an abbreviated/role-prefixed
// display caption, and leave unknown controls as text.
fn command_icon(name: &str) -> u16 {
    let n = normalized(source_label(name));
    if matches("Home", name) { 1 }
    else if matches("Back", name) { 9 }
    else if matches("Menu", name) || n.contains("setting") || n.contains("setup") { 3 }
    else if matches("Info", name) || matches!(n.as_str(), "info" | "keyinfo") { 7 }
    else {
        match group(name, Origin::Primary) {
            Group::Playback => 10, // Film
            Group::Audio => 11,    // Music
            Group::Inputs => 2,    // Devices
            _ => 0,
        }
    }
}
fn control_order(name: &str) -> u8 {
    let n = normalized(source_label(name));
    // Familiar transport order inside a group; everything else keeps its
    // original catalog order. This never changes a command or assignment.
    let has = |parts: &[&str]| parts.iter().any(|part| n.contains(*part));
    if matches("Play", name) || has(&["playpause"]) { 0 }
    else if has(&["pause"]) { 1 }
    else if has(&["stop"]) { 2 }
    else if has(&["rewind", "previous", "prevtrack", "skipback"]) { 3 }
    else if has(&["fastforward", "nexttrack", "skipforward", "skipnext"]) { 4 }
    else if matches("Mute", name) || matches("Input", name) { 0 }
    else { 5 }
}
fn button(info: &layout::BaseInfo, index: usize, label: String, x: u8, y: u8, w: u8, h: u8) -> Widget {
    let mut result = Widget::new(1, x, y);
    result.action = index as u16;
    result.w = w;
    result.h = h;
    result.font = 0;
    result.icon = command_icon(&info.names[index]);
    result.repeat = !matches!(info.routes[index], 3 | crate::mqtt::ROUTE)
        && ["Up", "Down", "Left", "Right", "Vol+", "Vol-", "Ch+", "Ch-"]
            .iter().any(|key| matches(key, &info.names[index]));
    result.label = label;
    result
}
fn origin_at(origins: &[Origin], index: usize) -> Origin {
    origins.get(index).copied().unwrap_or(Origin::Primary)
}
fn caption(info: &layout::BaseInfo, index: usize, origins: &[Origin]) -> String {
    let name = readable(&info.names[index]);
    match origin_at(origins, index) {
        Origin::Primary => name,
        Origin::Audio => format!("A: {name}"),
        Origin::Display => format!("D: {name}"),
    }
}

fn claim(index: u8, reps: &[usize], covered: &mut BTreeSet<usize>) -> Option<usize> {
    let index = index as usize;
    covered.insert(*reps.get(index)?).then_some(index)
}
fn available(info: &layout::BaseInfo, reps: &[usize], covered: &BTreeSet<usize>) -> Vec<usize> {
    (0..info.names.len())
        .filter(|&i| reps[i] == i && !covered.contains(&i))
        .collect()
}
fn quick_order(info: &layout::BaseInfo, origins: &[Origin], indices: &mut [usize]) {
    indices.sort_by_key(|&i| {
        let n = &info.names[i];
        // Activity audio mute and display input are preferable to the primary
        // device's duplicate-named but different commands.
        let rank = if matches("Back", n) { 0 }
        else if matches("Home", n) { 1 }
        else if matches("Menu", n) || normalized(n) == "keymenu" { 2 }
        else if matches("Mute", n) && origin_at(origins, i) == Origin::Audio { 3 }
        else if matches("Input", n) && origin_at(origins, i) == Origin::Display { 4 }
        else if matches("Mute", n) { 5 }
        else if matches("Input", n) { 6 }
        else if matches("Play", n) { 7 }
        else if matches("Info", n) || normalized(n) == "keyinfo" { 8 }
        else { 9 };
        (rank, group(n, origin_at(origins, i)), control_order(n), i)
    });
}

fn navigation_page(
    p: &Project,
    info: &layout::BaseInfo,
    style: Navigation,
    origins: &[Origin],
    reps: &[usize],
    covered: &mut BTreeSet<usize>,
) -> Option<Page> {
    let mut bindings = [None; 5];
    for (slot, item) in bindings.iter_mut().enumerate() {
        *item = claim(p.base[info.ext + 24 + slot], reps, covered);
    }
    let directions = [0, 1, 3, 4].iter().filter(|&&i| bindings[i].is_some()).count();
    let has_nav = bindings.iter().filter(|item| item.is_some()).count() >= 3
        || (style == Navigation::Gesture && directions >= 2);
    if !has_nav {
        // Sparse navigation commands are more useful as normal buttons.
        for index in bindings.iter().flatten() {
            covered.remove(&reps[*index]);
        }
        bindings = [None; 5];
    }
    let activity = info.kind == 1;
    if !has_nav && !activity {
        return None;
    }
    let mut widgets = Vec::new();
    let mut used = BTreeSet::new();
    if has_nav {
        if style == Navigation::Gesture && directions >= 2 {
            let mut pad = Widget::new(10, 0, 0);
            pad.w = 30;
            pad.h = 20;
            pad.label = "Touchpad".into();
            pad.font = 1;
            for (g, n) in [0, 4, 1, 3, 2].into_iter().enumerate() {
                if let Some(index) = bindings[n] {
                    pad.gesture[g] = index as u8;
                }
            }
            pad.repeat = pad.gesture[..4].iter().all(|&a| a == 255 || !matches!(info.routes[a as usize], 3 | crate::mqtt::ROUTE));
            widgets.push(pad);
        } else {
            for (n, (name, x, y)) in [
                ("Up", 10, 0), ("Left", 0, 7), ("OK", 10, 7),
                ("Right", 20, 7), ("Down", 10, 14),
            ].into_iter().enumerate() {
                if let Some(index) = bindings[n] {
                    let mut w = button(info, index, name.into(), x, y, 10, 6);
                    w.font = 1;
                    widgets.push(w);
                    used.insert(name.to_ascii_lowercase());
                }
            }
        }
    }
    let mut pos = 0usize;
    let top = if has_nav { 21 } else { 0 };
    let slots = if has_nav { 6 } else { 18 };
    if activity {
        for (kind, name, icon) in [(8, "Start act.", 12), (9, "End act.", 9)] {
            let mut w = Widget::new(kind, (pos % 3 * 10) as u8, top);
            w.label = name.into();
            w.icon = icon;
            w.font = 0;
            w.w = 10;
            w.h = 5;
            widgets.push(w);
            used.insert(name.to_ascii_lowercase());
            pos += 1;
        }
    }
    let mut remaining = available(info, reps, covered);
    quick_order(info, origins, &mut remaining);
    for i in remaining.into_iter().take(slots - pos) {
        covered.insert(reps[i]);
        let label = unique_caption(&caption(info, i, origins), 10, &mut used);
        let y = top + if has_nav { (pos / 3 * 6) as u8 } else { (pos / 3 * 5) as u8 };
        widgets.push(button(info, i, label, (pos % 3 * 10) as u8, y, 10, 5));
        pos += 1;
    }
    Some(Page {
        name: if activity { "Activity".into() } else { "Remote".into() },
        widgets,
    })
}

fn page_title(first: Group, last: Group, number: usize) -> String {
    let name = if first == last {
        first.name().to_owned()
    } else {
        format!("{} + {}", first.name(), last.name())
    };
    let suffix = if number > 1 { format!(" {number}") } else { String::new() };
    format!("{}{}", compact(&name, 31 - suffix.len()), suffix)
}
fn make_pages(
    p: &Project,
    info: &layout::BaseInfo,
    style: Navigation,
    origins: &[Origin],
    reps: &[usize],
    columns: usize,
    separate_groups: bool,
) -> Vec<Page> {
    let mut covered: BTreeSet<_> = p.base[40..55]
        .iter().filter_map(|&x| reps.get(x as usize).copied()).collect();
    let mut pages = Vec::new();
    if let Some(main) = navigation_page(p, info, style, origins, reps, &mut covered) {
        pages.push(main);
    }
    let mut remaining = available(info, reps, &covered);
    remaining.sort_by_key(|&i| (group(&info.names[i], origin_at(origins, i)), control_order(&info.names[i]), i));
    let grouped = |i: usize| group(&info.names[i], origin_at(origins, i));
    let per_page = columns * 6;
    let mut cursor = 0;
    let mut titles = BTreeMap::<(Group, Group), usize>::new();
    while cursor < remaining.len() {
        let first = grouped(remaining[cursor]);
        let mut end = (cursor + per_page).min(remaining.len());
        if separate_groups {
            end = (cursor..end).find(|&i| grouped(remaining[i]) != first).unwrap_or(end);
        }
        let last = grouped(remaining[end - 1]);
        let serial = titles.entry((first, last)).or_insert(0);
        *serial += 1;
        let mut used = BTreeSet::new();
        let widgets = remaining[cursor..end].iter().enumerate().map(|(j, &index)| {
            let (x, w, limit) = if columns == 2 {
                ((j % 2 * 15) as u8, 14, 15)
            } else {
                ((j % 3 * 10) as u8, 10, 10)
            };
            let y = if columns == 2 {
                // Six rows; two small visual gaps while keeping 40px targets.
                let row = j / columns;
                (row * 5 + row / 2) as u8
            } else {
                (j / columns * 5) as u8
            };
            let label = unique_caption(&caption(info, index, origins), limit, &mut used);
            button(info, index, label, x, y, w, 5)
        }).collect();
        pages.push(Page { name: page_title(first, last, *serial), widgets });
        cursor = end;
    }
    if pages.is_empty() {
        // This device genuinely needs only physical buttons. Keep the
        // protected firmware chrome and no duplicate touchscreen actions.
        let mut label = Widget::new(3, 1, 11);
        label.w = 28;
        label.h = 9;
        label.label = "Use physical keys".into();
        label.font = 1;
        pages.push(Page { name: "Remote".into(), widgets: vec![label] });
    }
    pages
}

/// Verify every distinct payload is covered once by the screen or keypad.
/// Legacy virtual navigation fields do not count as physical controls.
fn audit(p: &Project, reps: &[usize]) -> Result<Coverage> {
    let mut physical = BTreeSet::new();
    let mut physical_keys = 0;
    for &a in &p.base[40..55] {
        if let Some(&index) = reps.get(a as usize) {
            physical_keys += 1;
            physical.insert(index);
        }
    }
    let mut screen = BTreeSet::new();
    for w in p.pages.iter().flat_map(|page| page.widgets.iter()) {
        let actions: Vec<_> = match w.kind {
            1 => vec![w.action as usize],
            10 => w.gesture.iter().filter(|&&a| a != 255).map(|&a| a as usize).collect(),
            _ => Vec::new(),
        };
        for a in actions {
            let index = *reps.get(a).ok_or("Generated invalid command binding")?;
            if physical.contains(&index) || !screen.insert(index) {
                return Err("Generated duplicate physical/touchscreen signal".into());
            }
        }
    }
    let distinct = reps.iter().copied().collect::<BTreeSet<_>>().len();
    if physical.len() + screen.len() != distinct {
        return Err("Generated layout omitted a command".into());
    }
    let bytes = p.compile()?.len();
    Ok(Coverage {
        commands: reps.len(),
        physical_keys,
        physical: physical.len(),
        touchscreen: screen.len(),
        aliases: reps.len() - distinct,
        pages: p.pages.len(),
        bytes,
    })
}
/// Regeneration is transactional. No record, identity, activity step, icon
/// asset or existing physical mapping is removed, and failure leaves p intact.
pub fn generate(p: &Project, style: Navigation, fill_missing: bool, origins: &[Origin]) -> Result<Plan> {
    let mut next = p.clone();
    next.base = layout::promote(&next.base)?;
    let info = layout::base_info(&next.base)?;
    if fill_missing && info.kind == 0 {
        self::fill_missing(&mut next)?;
    }
    let info = layout::base_info(&next.base)?;
    let reps = representatives(&next)?;
    next.initial = 0;
    let mut error = String::new();
    for (columns, separate) in [(2, true), (2, false), (3, false)] {
        next.pages = make_pages(&next, &info, style, origins, &reps, columns, separate);
        match audit(&next, &reps) {
            Ok(coverage) => return Ok(Plan { project: next, coverage }),
            Err(e) => error = e,
        }
    }
    Err(format!("All commands cannot fit this profile without loss: {error}. Select fewer commands or split the device; the original is unchanged."))
}

pub fn all_supported(model: &Model) -> Vec<bool> {
    model.commands.iter().map(|v| model.source != "synthetic-demo" && catalog::encode(v).is_ok()).collect()
}
pub fn device(model: &Model, name: &str, selected: &[bool], style: Navigation) -> Result<Plan> {
    if model.source == "synthetic-demo" {
        return Err("Synthetic demonstration cannot be transferred".into());
    }
    if selected.len() != model.commands.len() {
        return Err("Catalog selection changed; select the model again".into());
    }
    let count = selected.iter().filter(|&&checked| checked).count();
    if count == 0 || count > 128 {
        return Err("Choose 1–128 supported commands for this profile".into());
    }
    let records = model.commands.iter().zip(selected).filter(|(_, checked)| **checked)
        .map(|(v, _)| {
            let (kind, bytes) = catalog::encode(v)?;
            Ok((v["name"].as_str().unwrap_or("Command").to_owned(), kind, bytes))
        }).collect::<Result<Vec<_>>>()?;
    let p = Project {
        name: name.to_owned(),
        base: layout::make_base(name, &records)?,
        ..Project::default()
    };
    generate(&p, style, true, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project(names: &[&str]) -> Project {
        let records: Vec<_> = names.iter().enumerate().map(|(i, n)| {
            (n.to_string(), 1, vec![192, 168, 1, 8, 0x50, 0, i as u8])
        }).collect();
        Project {
            name: "Test remote".into(),
            base: layout::make_base("Test remote", &records).unwrap(),
            ..Default::default()
        }
    }
    fn assert_valid(plan: &Plan) {
        let bytes = plan.project.compile().unwrap();
        let back = Project::decode(&bytes).unwrap();
        assert_eq!(back.compile().unwrap(), bytes);
        assert_eq!(audit(&back, &representatives(&back).unwrap()).unwrap(), plan.coverage);
        assert_eq!(plan.coverage.physical + plan.coverage.touchscreen + plan.coverage.aliases, plan.coverage.commands);
        assert!(plan.coverage.pages <= 8);
    }
    #[test]
    fn keypad_then_screen_no_duplicates() {
        let names = KEYS.into_iter().chain(["Up", "Down", "Left", "Right", "OK",
            "Back", "Home", "Menu", "Play", "Pause", "HDMI1", "PictureMode", "Unknown function"]).collect::<Vec<_>>();
        let p = project(&names);
        let original = p.clone();
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.coverage.physical_keys, 15);
        assert_eq!(plan.coverage.touchscreen, names.len() - 15);
        assert_eq!(p, original);
        assert_valid(&plan);
        assert!(plan.project.pages.iter().flat_map(|p| &p.widgets).all(|w| w.kind != 10));
    }
    #[test]
    fn apple_touchpad_uses_directions_and_tap_once() {
        let p = project(&["Power", "Up", "Down", "Left", "Right", "OK", "Back", "Home", "Play"]);
        assert_eq!(Navigation::for_device("Apple TV 4K"), Navigation::Gesture);
        let plan = generate(&p, Navigation::Gesture, true, &[]).unwrap();
        let pad = plan.project.pages[0].widgets.iter().find(|w| w.kind == 10).unwrap();
        assert_eq!((pad.x, pad.y, pad.w, pad.h), (0, 0, 30, 20));
        assert_eq!(pad.gesture, [1, 2, 3, 4, 5, 255]);
        assert_eq!(plan.coverage.touchscreen, 8);
        assert_valid(&plan);
    }
    #[test]
    fn ambiguous_power_and_existing_bindings_are_preserved() {
        let mut p = project(&["Power", "Power Toggle", "Vol+", "Volume Down", "Special", "Input"]);
        // Explicit custom key assignment must win instead of name heuristics.
        p.base[43] = 4;
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.project.base[43], 4);
        assert_eq!(plan.project.base[47], 2);
        assert_eq!(plan.project.base[51], 3);
        assert_valid(&plan);
        let p = project(&["Power", "Power Toggle", "Power On", "Power Off"]);
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.project.base[43], 255);
        assert_eq!(plan.coverage.touchscreen, 4);
        assert_valid(&plan);
        let repeated = project(&["Power", "Power"]);
        let plan = generate(&repeated, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.project.base[43], 255);
        assert_eq!(plan.coverage.touchscreen, 2);
        assert_valid(&plan);
    }
    #[test]
    fn byte_identical_aliases_share_control_and_are_retained() {
        let mut p = project(&["Power", "Alias", "Back"]);
        let info = layout::base_info(&p.base).unwrap();
        let first = info.offsets[0];
        let alias = info.offsets[1];
        let bytes = p.base[first + 28..first + 35].to_vec();
        p.base[alias + 28..alias + 35].copy_from_slice(&bytes);
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.coverage.aliases, 1);
        assert_eq!(plan.coverage.commands, 3);
        assert_eq!(plan.coverage.physical, 1);
        assert_eq!(plan.coverage.touchscreen, 1);
        assert_eq!(signals(&plan.project).unwrap(), signals(&p).unwrap());
        assert_valid(&plan);
    }
    #[test]
    fn dense_profile_covers_all_128_commands() {
        let names = (0..128).map(|n| format!("Unique control {n}")).collect::<Vec<_>>();
        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
        let p = project(&refs);
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.coverage.touchscreen, 128);
        assert_eq!(plan.coverage.pages, 8);
        assert_valid(&plan);
    }
    #[test]
    fn role_specific_activity_and_sequences_keep_their_bindings() {
        let mut p = project(&["Power", "Up", "Down", "Left", "Right", "OK", "Volume Up", "Volume Down", "TV Input", "Mute", "Display HDMI1"]);
        fill_missing(&mut p).unwrap();
        let mut retain = [0; 8];
        retain[0] = 7;
        p.base = layout::set_activity(
            &p.base, true,
            &[layout::ActivityStep { command: 0, delay_ms: 200, retain }],
            &[layout::ActivityStep { command: 8, delay_ms: 50, retain: [0; 8] }],
        ).unwrap();
        let mut origins = vec![Origin::Primary; 11];
        origins[6] = Origin::Audio;
        origins[7] = Origin::Audio;
        origins[9] = Origin::Audio;
        origins[8] = Origin::Display;
        origins[10] = Origin::Display;
        let plan = generate(&p, Navigation::Gesture, false, &origins).unwrap();
        assert_eq!(plan.project.base, p.base);
        assert_eq!(plan.project.pages[0].widgets.iter().filter(|w| matches!(w.kind, 8 | 9)).count(), 2);
        assert_valid(&plan);
    }
    #[test]
    fn cannot_fit_never_returns_partial_layout() {
        let names = (0..128).map(|n| format!("Unique control {n}")).collect::<Vec<_>>();
        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut p = project(&refs);
        p.base = layout::set_activity(&p.base, true, &[], &[]).unwrap();
        let original = p.clone();
        // 128 individual commands plus two activity actions exceed the
        // unchanged firmware's 128 widget limit; no hidden omissions.
        assert!(generate(&p, Navigation::Buttons, false, &[]).is_err());
        assert_eq!(p, original);
    }
    #[test]
    fn generated_icons_use_existing_firmware_ids_and_keep_command_coverage() {
        let p = project(&["Power", "Play", "Pause", "Stop", "Mute", "Input", "Settings", "Unknown"]);
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        let widgets: Vec<_> = plan.project.pages.iter().flat_map(|p| p.widgets.iter()).collect();
        for (name, icon) in [("Play", 10), ("Pause", 10), ("Stop", 10), ("Mute", 11), ("Input", 2), ("Settings", 3), ("Unknown", 0)] {
            let w = widgets.iter().find(|w| w.label == name).unwrap();
            assert_eq!(w.icon, icon);
        }
        assert_valid(&plan);
    }
    #[test]
    fn physical_only_profile_keeps_valid_empty_control_page() {
        let p = project(&KEYS);
        let plan = generate(&p, Navigation::Buttons, true, &[]).unwrap();
        assert_eq!(plan.coverage.physical_keys, 15);
        assert_eq!(plan.coverage.touchscreen, 0);
        assert_valid(&plan);
    }
}

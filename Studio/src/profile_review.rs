//! Local, semantic review of exact readback and proposed profile images.
//! No device requests or mutation; the existing install/readback gate is unchanged.
use crate::{device, layout::{self, Project, Widget}, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub item: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub status: &'static str,
}
impl Change {
    fn of<T: PartialEq>(item: String, before: Option<&T>, after: Option<&T>,
        describe: impl Fn(&T) -> String) -> Self {
        let status = match (before, after) {
            (None, Some(_)) => "Added",
            (Some(_), None) => "Removed",
            (a, b) if a == b => "Unchanged",
            _ => "Changed",
        };
        Self { item, before: before.map(&describe), after: after.map(describe), status }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub project: Project,
    pub bytes: usize,
    pub commands: usize,
    pub legacy: bool,
}
impl Snapshot {
    fn decode(blob: &[u8]) -> Result<Self> {
        let legacy = !blob.starts_with(b"PDP4");
        let project = if legacy { layout::recover_legacy(blob)? } else { Project::decode(blob)? };
        let commands = layout::base_info(&project.base)?.names.len();
        Ok(Self { project, bytes: blob.len(), commands, legacy })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct PageReview {
    pub slot: usize,
    pub change: Change,
    pub widgets: Vec<Change>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    pub installed: Option<Snapshot>,
    pub proposed: Snapshot,
    pub commands: Vec<Change>,
    pub navigation: Vec<Change>,
    pub pages: Vec<PageReview>,
    pub start: Vec<Change>,
    pub stop: Vec<Change>,
    pub initial: Change,
    pub icons: Change,
    pub profile_name: Change,
    pub kind: Change,
}
type Signal = device::Signal;
fn signal(p: &Project, i: &layout::BaseInfo, index: u8) -> Option<Signal> {
    device::signal(&p.base, i, index)
}
fn describe_signal(s: &Signal) -> String {
    let route = match s.1 { 0 => "IR", 1 => "UDP", 2 => "BLE GATT", 3 => "Sequence", 4 => "BLE HID", 5 => "MQTT", _ => "Unknown" };
    format!("{} · {} · {:08X}", s.0, route, crc32fast::hash(&s.2))
}
fn name(s: &Option<Signal>) -> String {
    s.as_ref().map(describe_signal).unwrap_or_else(|| "Unassigned".into())
}
fn rows<T: PartialEq>(before: &[T], after: &[T], noun: &str,
    describe: impl Fn(&T) -> String) -> Vec<Change> {
    (0..before.len().max(after.len())).map(|n|
        Change::of(format!("{noun} {}", n + 1), before.get(n), after.get(n), &describe)
    ).collect()
}
#[derive(Clone, Debug, PartialEq)]
struct Control {
    widget: Widget,
    bindings: Vec<Option<Signal>>,
    link: Option<String>,
    custom: Option<layout::Icon>,
}
impl Control {
    fn new(p: &Project, i: &layout::BaseInfo, w: &Widget) -> Self {
        let mut widget = w.clone();
        let mut bindings = vec![];
        if w.kind == 1 {
            bindings.push(signal(p, i, w.action as u8));
            widget.action = 0; // compare resolved signals, not table positions
        } else if w.kind == 10 {
            bindings = w.gesture.iter().map(|&n| signal(p, i, n)).collect();
            widget.gesture = [255; 6];
        }
        let link = if w.kind == 2 {
            p.pages.get(w.action as usize).map(|page| page.name.clone())
        } else { None };
        let custom = if w.icon >= 0x8000 { p.icons.get((w.icon - 0x8000) as usize).cloned() } else { None };
        // Icon display names are not persisted on the wire. Ignore them if
        // a future decoder synthesizes different labels for identical pixels.
        let custom = custom.map(|mut icon| { icon.name.clear(); icon });
        if custom.is_some() { widget.icon = 0x8000; }
        Self { widget, bindings, link, custom }
    }
    fn describe(&self) -> String {
        let w = &self.widget;
        let kind = layout::TYPES.get(w.kind.saturating_sub(1) as usize).copied().unwrap_or("Widget");
        let mut out = format!("{kind}: {} · ({}, {}) {}×{} cells", w.label, w.x, w.y, w.w, w.h);
        for (n, binding) in self.bindings.iter().enumerate() {
            let key = if w.kind == 10 { ["Up", "Down", "Left", "Right", "Tap", "Hold"][n] } else { "Command" };
            if binding.is_some() || w.kind == 1 {
                out.push_str(&format!("\n{key}: {}", name(binding)));
            }
        }
        if let Some(link) = &self.link { out.push_str(&format!("\nPage {}: {link}", w.action + 1)); }
        if w.kind == 10 { out.push_str(&format!("\nThreshold {} px · step {} px · hold {} ms", w.threshold, w.step, w.hold)); }
        if w.repeat { out.push_str(" · Repeat"); }
        let icon = if let Some(i) = &self.custom {
            format!("custom {:08X}", crc32fast::hash(&i.data))
        } else { layout::ICON_NAMES.get(w.icon as usize).copied().unwrap_or("Unknown").to_owned() };
        out.push_str(&format!("\nIcon {icon} · font {} · {:04X}/{:04X}/{:04X}", w.font, w.bg, w.fg, w.edge));
        out
    }
}
#[derive(Clone, Debug, PartialEq)]
struct Step {
    signal: Option<Signal>,
    delay: u16,
    retain: [u8; 8],
}
fn steps(p: &Project, i: &layout::BaseInfo) -> Result<(Vec<Step>, Vec<Step>)> {
    let (start, stop) = layout::activity_steps(&p.base)?;
    let convert = |s: Vec<layout::ActivityStep>| s.into_iter().map(|s| Step {
        signal: signal(p, i, s.command), delay: s.delay_ms, retain: s.retain,
    }).collect();
    Ok((convert(start), convert(stop)))
}
fn describe_step(s: &Step) -> String {
    let retain = if s.retain == [0; 8] { "None".into() }
        else { s.retain.iter().map(|b| format!("{b:02x}")).collect::<String>() };
    format!("{} · delay {} ms · retain {retain}", name(&s.signal), s.delay)
}
fn initial(p: &Project) -> (u8, String) {
    (p.initial, p.pages.get(p.initial as usize).map(|page| page.name.clone()).unwrap_or_default())
}
fn describe_initial(v: &(u8, String)) -> String { format!("Page {}: {}", v.0 + 1, v.1) }
fn describe_icons(v: &Vec<layout::Icon>) -> String {
    let mut out = format!("{} custom icons", v.len());
    for (n, icon) in v.iter().enumerate() {
        out.push_str(&format!("
#{} · {}×{} · {:08X}{}", n+1, icon.w, icon.h,
            crc32fast::hash(&icon.data), if icon.mask { " · transparency" } else { "" }));
    }
    out
}
pub fn compare(proposed: &[u8], installed: Option<&[u8]>) -> Result<Details> {
    let proposed = Snapshot::decode(proposed)?;
    let installed = installed.map(Snapshot::decode).transpose()?;
    let p = &proposed.project;
    let pi = layout::base_info(&p.base)?;
    let old = installed.as_ref().map(|s| &s.project);
    let oi = old.map(|p| layout::base_info(&p.base)).transpose()?;
    let new_commands: Vec<_> = (0..pi.names.len()).filter_map(|n| signal(p, &pi, n as u8)).collect();
    let old_commands: Vec<_> = old.zip(oi.as_ref()).map(|(p, i)|
        (0..i.names.len()).filter_map(|n| signal(p, i, n as u8)).collect()).unwrap_or_default();
    let commands = rows(&old_commands, &new_commands, "Command", describe_signal);
    let navigation = ["Up", "Left", "OK", "Right", "Down"].iter().enumerate().map(|(n, key)| {
        let a = old.zip(oi.as_ref()).and_then(|(p, i)| signal(p, i, p.base[i.ext + 24 + n]));
        let b = signal(p, &pi, p.base[pi.ext + 24 + n]);
        Change::of(key.to_string(), a.as_ref(), b.as_ref(), describe_signal)
    }).collect();
    let pages = (0..old.map_or(0, |p| p.pages.len()).max(p.pages.len())).map(|slot| {
        let a = old.and_then(|p| p.pages.get(slot));
        let b = p.pages.get(slot);
        let before: Vec<_> = old.zip(oi.as_ref()).zip(a).map(|((p, i), page)|
            page.widgets.iter().map(|w| Control::new(p, i, w)).collect()).unwrap_or_default();
        let after: Vec<_> = b.map(|page| page.widgets.iter().map(|w| Control::new(p, &pi, w)).collect()).unwrap_or_default();
        let widgets = rows(&before, &after, "Widget", Control::describe);
        let a_state = a.map(|page| (page.name.clone(), before));
        let b_state = b.map(|page| (page.name.clone(), after));
        let change = Change::of(format!("Page {}", slot + 1), a_state.as_ref(), b_state.as_ref(),
            |(title, widgets)| format!("{title} · {} widgets", widgets.len()));
        PageReview { slot, change, widgets }
    }).collect();
    let (new_start, new_stop) = steps(p, &pi)?;
    let (old_start, old_stop) = old.zip(oi.as_ref()).map(|(p, i)| steps(p, i)).transpose()?.unwrap_or_default();
    let start = rows(&old_start, &new_start, "Step", describe_step);
    let stop = rows(&old_stop, &new_stop, "Step", describe_step);
    let initial = Change::of("Initial page".into(), old.map(initial).as_ref(),
        Some(&initial(p)), describe_initial);
    let icons = Change::of("Custom icon assets".into(), old.map(|p| &p.icons), Some(&p.icons), describe_icons);
    let profile_name = Change::of("Profile name".into(), old.map(|p| &p.name), Some(&p.name), String::clone);
    let kind = Change::of("Profile type".into(), oi.as_ref().map(|i| &i.kind), Some(&pi.kind),
        |k| if *k == 1 { "Activity".into() } else { "Device".into() });
    Ok(Details { installed, proposed, commands, navigation, pages, start, stop, initial, icons, profile_name, kind })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        let mut p = Project::from_base(&layout::make_base("Test", &[
            ("Up".into(), 1, vec![192,168,1,8,0x50,0,1]),
            ("Down".into(), 1, vec![192,168,1,8,0x50,0,2]),
        ]).unwrap()).unwrap();
        p.pages[0].name = "Navigation".into();
        p
    }
    #[test]
    fn identical_and_changed_signal() {
        let p = project();
        let b = p.compile().unwrap();
        let same = compare(&b, Some(&b)).unwrap();
        assert_eq!(same.pages[0].change.status, "Unchanged");
        assert!(same.commands.iter().all(|c| c.status == "Unchanged"));
        let mut changed = p.clone();
        let i = layout::base_info(&changed.base).unwrap();
        changed.base[i.offsets[0] + 34] = 9;
        let diff = compare(&changed.compile().unwrap(), Some(&b)).unwrap();
        assert_eq!(diff.commands[0].status, "Changed");
        assert_eq!(diff.pages[0].change.status, "Changed");
        assert_eq!(diff.pages[0].widgets[0].status, "Changed");
    }
    #[test]
    fn page_add_remove_and_activity_delay() {
        let mut p = project();
        p.base = layout::set_activity(&p.base, true, &[layout::ActivityStep{command:0,delay_ms:100,retain:[0;8]}], &[]).unwrap();
        let b = p.compile().unwrap();
        let mut q = p.clone();
        q.pages.push(layout::Page{name:"More".into(),widgets:vec![]});
        q.base = layout::set_activity(&q.base, true, &[layout::ActivityStep{command:0,delay_ms:200,retain:[0;8]}], &[]).unwrap();
        let c = q.compile().unwrap();
        let diff = compare(&c, Some(&b)).unwrap();
        assert_eq!(diff.pages[1].change.status,"Added");
        assert_eq!(diff.start[0].status,"Changed");
        assert_eq!(compare(&b,Some(&c)).unwrap().pages[1].change.status,"Removed");
        assert_eq!(compare(&b,None).unwrap().pages[0].change.status,"Added");
    }
    #[test]
    fn legacy_preview_is_explicit() {
        let p = project();
        let b = p.compile().unwrap();
        let diff = compare(&b,Some(&p.base)).unwrap();
        assert!(diff.installed.unwrap().legacy);
        assert!(!diff.proposed.legacy);
    }
}

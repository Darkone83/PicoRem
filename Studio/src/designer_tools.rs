//! Local-only designer editing primitives. The PDP4 encoder remains the authority.
use crate::{
    layout::{self, Icon, Page, Project, Widget},
    Result,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const HISTORY_LIMIT: usize = 24;
#[derive(Default)]
pub struct History {
    owner: Option<String>,
    last: Option<Project>,
    undo: Vec<Project>,
    redo: Vec<Project>,
    grouping: bool,
}
impl History {
    /// Changes made outside the designer invalidate its old snapshots.
    pub fn enter(&mut self, owner: Option<&str>, project: &Project) {
        if self.owner.as_deref() != owner || self.last.as_ref() != Some(project) {
            *self = Self {
                owner: owner.map(str::to_owned),
                last: Some(project.clone()),
                ..Self::default()
            };
        }
    }
    pub fn record(&mut self, project: &Project, continuous: bool) {
        if self.last.as_ref() != Some(project) {
            if let Some(previous) = self.last.replace(project.clone()) {
                if !self.grouping {
                    self.undo.push(previous);
                    if self.undo.len() > HISTORY_LIMIT {
                        self.undo.remove(0);
                    }
                }
            }
            self.redo.clear();
            self.grouping = continuous;
        } else if !continuous {
            self.grouping = false;
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self, project: &mut Project) -> bool {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(project, previous));
            self.last = Some(project.clone());
            self.grouping = false;
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self, project: &mut Project) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(project, next));
            self.last = Some(project.clone());
            self.grouping = false;
            true
        } else {
            false
        }
    }
}
pub fn selection(
    p: &Project,
    page: usize,
    indices: &BTreeSet<usize>,
) -> Result<Vec<(usize, Widget)>> {
    let widgets = &p.pages.get(page).ok_or("Page not found")?.widgets;
    if indices.is_empty() {
        return Err("Select at least one widget".into());
    }
    indices
        .iter()
        .map(|&i| {
            widgets
                .get(i)
                .cloned()
                .map(|w| (i, w))
                .ok_or_else(|| "Selection is no longer valid".into())
        })
        .collect()
}
fn translated(w: &Widget, dx: i32, dy: i32) -> Option<Widget> {
    let (x, y) = (i32::from(w.x) + dx, i32::from(w.y) + dy);
    if x < 0 || y < 0 || x + i32::from(w.w) > 30 || y + i32::from(w.h) > 33 {
        return None;
    }
    Some(Widget {
        x: x as u8,
        y: y as u8,
        ..w.clone()
    })
}
/// Move a selection atomically relative to its original coordinates.
pub fn move_group(
    p: &mut Project,
    page: usize,
    original: &[(usize, Widget)],
    dx: i32,
    dy: i32,
) -> Result<()> {
    let mut next = p.pages.get(page).ok_or("Page not found")?.widgets.clone();
    for (i, w) in original {
        let w = translated(w, dx, dy).ok_or("Group would enter a protected region")?;
        *next.get_mut(*i).ok_or("Selection changed")? = w;
    }
    if !geometry(&next) {
        return Err("Group would overlap a touch target".into());
    }
    p.pages[page].widgets = next;
    Ok(())
}
fn geometry(widgets: &[Widget]) -> bool {
    widgets.iter().enumerate().all(|(i, w)| {
        w.w > 0
            && w.h > 0
            && u16::from(w.x) + u16::from(w.w) <= 30
            && u16::from(w.y) + u16::from(w.h) <= 33
            && (!w.interactive()
                || (w.w >= 5
                    && w.h >= 5
                    && !widgets[..i].iter().any(|b| b.interactive() && b.overlap(w))))
    })
}
/// All arrangement operations use whole grid cells and commit atomically.
#[derive(Clone, Copy, Debug)]
pub enum Arrange {
    Left,
    HCenter,
    Right,
    Top,
    VCenter,
    Bottom,
    SpaceHorizontal,
    SpaceVertical,
    Width,
    Height,
}

pub fn arrange(
    p: &mut Project,
    page: usize,
    indices: &BTreeSet<usize>,
    primary: Option<usize>,
    op: Arrange,
) -> Result<()> {
    let items = selection(p, page, indices)?;
    if items.len() < 2 {
        return Err("Select at least two widgets".into());
    }
    let mut next = p.pages[page].widgets.clone();
    let left = items.iter().map(|(_, w)| u16::from(w.x)).min().unwrap();
    let top = items.iter().map(|(_, w)| u16::from(w.y)).min().unwrap();
    let right = items
        .iter()
        .map(|(_, w)| u16::from(w.x) + u16::from(w.w))
        .max()
        .unwrap();
    let bottom = items
        .iter()
        .map(|(_, w)| u16::from(w.y) + u16::from(w.h))
        .max()
        .unwrap();
    let anchor = items
        .iter()
        .find(|(i, _)| Some(*i) == primary)
        .unwrap_or(&items[0])
        .1
        .clone();
    match op {
        Arrange::SpaceHorizontal | Arrange::SpaceVertical => {
            if items.len() < 3 {
                return Err("Select at least three widgets to distribute".into());
            }
            let horizontal = matches!(op, Arrange::SpaceHorizontal);
            let mut sorted = items.clone();
            sorted.sort_by_key(|(i, w)| (if horizontal { w.x } else { w.y }, *i));
            let (start, end) = if horizontal {
                (left, right)
            } else {
                (top, bottom)
            };
            let occupied: u16 = sorted
                .iter()
                .map(|(_, w)| u16::from(if horizontal { w.w } else { w.h }))
                .sum();
            let free = (end - start)
                .checked_sub(occupied)
                .ok_or("Insufficient space between selected widgets")?;
            let gaps = (sorted.len() - 1) as u16;
            let mut used = 0;
            for (j, (i, w)) in sorted.iter().enumerate() {
                let pos = start + used + (free * j as u16 + gaps / 2) / gaps;
                if horizontal {
                    next[*i].x = pos as u8;
                    used += u16::from(w.w);
                } else {
                    next[*i].y = pos as u8;
                    used += u16::from(w.h);
                }
            }
        }
        _ => {
            for (i, w) in &items {
                let v = &mut next[*i];
                match op {
                    Arrange::Left => v.x = left as u8,
                    Arrange::Right => v.x = (right - u16::from(w.w)) as u8,
                    Arrange::HCenter => v.x = ((left + right - u16::from(w.w)) / 2) as u8,
                    Arrange::Top => v.y = top as u8,
                    Arrange::Bottom => v.y = (bottom - u16::from(w.h)) as u8,
                    Arrange::VCenter => v.y = ((top + bottom - u16::from(w.h)) / 2) as u8,
                    Arrange::Width => v.w = anchor.w,
                    Arrange::Height => v.h = anchor.h,
                    _ => unreachable!(),
                }
            }
        }
    }
    if !geometry(&next) {
        return Err("Arrangement would overlap a touch target, enter a protected region or break minimum size".into());
    }
    p.pages[page].widgets = next;
    Ok(())
}

/// Clone a page with its existing bindings; a self-link points at its copied page.
pub fn duplicate_page(p: &mut Project, page: usize) -> Result<usize> {
    if p.pages.len() >= 8 {
        return Err("Maximum eight pages".into());
    }
    let mut copy = p.pages.get(page).ok_or("Page not found")?.clone();
    let index = p.pages.len();
    let prefix: String = copy.name.chars().take(23).collect();
    copy.name = format!("{prefix} copy {}", index + 1);
    for w in &mut copy.widgets {
        if w.kind == 2 && w.action as usize == page {
            w.action = index as u16;
        }
    }
    let mut next = p.clone();
    next.pages.push(copy);
    next.validate_layout()?;
    if p.compile().is_ok() {
        next.compile()?;
    }
    *p = next;
    Ok(index)
}

/// Reorder without changing link destinations or the initial page identity.
pub fn reorder_page(p: &mut Project, from: usize, to: usize) -> Result<()> {
    if from >= p.pages.len() || to >= p.pages.len() {
        return Err("Page not found".into());
    }
    let remap = |i: usize| {
        if i == from {
            to
        } else if from < to && i > from && i <= to {
            i - 1
        } else if to < from && i >= to && i < from {
            i + 1
        } else {
            i
        }
    };
    let mut next = p.clone();
    let page = next.pages.remove(from);
    next.pages.insert(to, page);
    next.initial = remap(next.initial as usize) as u8;
    for page in &mut next.pages {
        for w in &mut page.widgets {
            if w.kind == 2 && (w.action as usize) < p.pages.len() {
                w.action = remap(w.action as usize) as u16;
            }
        }
    }
    next.validate_layout()?;
    if p.compile().is_ok() {
        next.compile()?;
    }
    *p = next;
    Ok(())
}

pub fn remove_group(p: &mut Project, page: usize, indices: &BTreeSet<usize>) -> Result<()> {
    selection(p, page, indices)?;
    for &i in indices.iter().rev() {
        p.pages[page].widgets.remove(i);
    }
    Ok(())
}
/// Preserve all relative positions. Find the nearest free origin with no mutation
/// if the entire group cannot fit. Decorative overlays retain PDP4 semantics.
pub fn insert_group(p: &mut Project, page: usize, widgets: &[Widget]) -> Result<BTreeSet<usize>> {
    let current = &p.pages.get(page).ok_or("Page not found")?.widgets;
    let n = widgets.len();
    if n == 0 || !geometry(widgets) {
        return Err("Clipboard has invalid geometry".into());
    }
    if current.len() + n > 32 || p.pages.iter().map(|p| p.widgets.len()).sum::<usize>() + n > 128 {
        return Err("Widget limit reached (32/page, 128/profile)".into());
    }
    let minx = widgets.iter().map(|w| w.x).min().unwrap() as i32;
    let miny = widgets.iter().map(|w| w.y).min().unwrap() as i32;
    let maxx = widgets
        .iter()
        .map(|w| w.x as i32 + w.w as i32)
        .max()
        .unwrap();
    let maxy = widgets
        .iter()
        .map(|w| w.y as i32 + w.h as i32)
        .max()
        .unwrap();
    let mut origins = Vec::new();
    for y in 0..=33 - (maxy - miny) {
        for x in 0..=30 - (maxx - minx) {
            if x == minx && y == miny {
                continue;
            }
            origins.push((x, y));
        }
    }
    origins.sort_by_key(|&(x, y)| ((x - minx - 1).abs() + (y - miny - 1).abs(), y, x));
    origins.push((minx, miny)); // useful on an empty destination page
    for (x, y) in origins {
        let candidate: Vec<_> = widgets
            .iter()
            .filter_map(|w| translated(w, x - minx, y - miny))
            .collect();
        if candidate.len() != n
            || candidate
                .iter()
                .any(|w| w.interactive() && current.iter().any(|b| b.interactive() && b.overlap(w)))
        {
            continue;
        }
        let start = current.len();
        // Prevent noninteractive duplicates from being exactly superimposed.
        if candidate.iter().any(|w| current.iter().any(|b| b == w)) {
            continue;
        }
        p.pages[page].widgets.extend(candidate);
        return Ok((start..start + n).collect());
    }
    Err("No free grid space for the complete group".into())
}
/// Clipboard is deliberately bound to the source command/icon/page identity.
#[derive(Clone)]
pub struct Clipboard {
    owner: String,
    base: Vec<u8>,
    icons: Vec<Icon>,
    pages: Vec<String>,
    widgets: Vec<Widget>,
}
impl Clipboard {
    pub fn copy(owner: &str, p: &Project, page: usize, indices: &BTreeSet<usize>) -> Result<Self> {
        Ok(Self {
            owner: owner.into(),
            base: p.base.clone(),
            icons: p.icons.clone(),
            pages: p.pages.iter().map(|p| p.name.clone()).collect(),
            widgets: selection(p, page, indices)?
                .into_iter()
                .map(|(_, w)| w)
                .collect(),
        })
    }
    pub fn count(&self) -> usize {
        self.widgets.len()
    }
    pub fn paste(&self, owner: &str, p: &mut Project, page: usize) -> Result<BTreeSet<usize>> {
        if self.owner != owner
            || self.base != p.base
            || !p.icons.starts_with(&self.icons)
            || !p
                .pages
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>()
                .starts_with(&self.pages)
        {
            return Err(
                "Clipboard bindings changed. Copy again, or use a reusable page template.".into(),
            );
        }
        insert_group(p, page, &self.widgets)
    }
}
/// Portable visual template. Names, not raw command indices, bind to the
/// destination. Missing/ambiguous actions reject the entire transaction.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    schema: u8,
    pub page: Page,
    source_page: usize,
    pages: Vec<String>,
    commands: Vec<String>,
    icons: Vec<Icon>,
}
impl Template {
    pub fn capture(p: &Project, page: usize) -> Result<Self> {
        p.validate_layout()?;
        let commands = if p.base.is_empty() {
            vec![]
        } else {
            layout::base_info(&p.base)?.names
        };
        let t = Self {
            schema: 1,
            page: p.pages.get(page).ok_or("Page not found")?.clone(),
            source_page: page,
            pages: p.pages.iter().map(|p| p.name.clone()).collect(),
            commands,
            icons: p.icons.clone(),
        };
        t.validate()?;
        Ok(t)
    }
    fn validate(&self) -> Result<()> {
        if self.schema != 1
            || self.pages.is_empty()
            || self.pages.len() > 8
            || self.source_page >= self.pages.len()
            || self.commands.len() > 128
            || self.commands.iter().any(|s| s.len() > 23)
            || self.pages.iter().any(|s| s.len() > 31)
            || self.icons.iter().any(|i| i.name.len() > 255)
        {
            return Err("Unsupported or invalid page template".into());
        }
        let test = Project {
            pages: vec![self.page.clone()],
            icons: self.icons.clone(),
            initial: 0,
            ..Default::default()
        };
        test.validate_layout()?;
        for w in &self.page.widgets {
            if w.kind == 1
                && w.action != 65535
                && w.action != 255
                && w.action as usize >= self.commands.len()
                || w.kind == 2 && w.action as usize >= self.pages.len()
                || w.kind == 10
                    && w.gesture
                        .iter()
                        .any(|&a| a != 255 && a as usize >= self.commands.len())
            {
                return Err("Invalid template action reference".into());
            }
        }
        Ok(())
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > 1024 * 1024 {
            return Err("Template exceeds 1 MiB".into());
        }
        let t: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        t.validate()?;
        Ok(t)
    }
    pub fn apply(&self, p: &Project, page: usize) -> Result<Project> {
        self.validate()?;
        let mut next = p.clone();
        if page >= next.pages.len() {
            return Err("Page not found".into());
        }
        let info = if p.base.is_empty() {
            None
        } else {
            Some(layout::base_info(&p.base)?)
        };
        let resolve = |a: usize| -> Result<usize> {
            let name = self
                .commands
                .get(a)
                .ok_or("Template has an unassigned command")?;
            if self
                .commands
                .iter()
                .filter(|n| n.eq_ignore_ascii_case(name))
                .count()
                != 1
            {
                return Err(format!("Template source command '{name}' is ambiguous"));
            }
            let found: Vec<_> = info
                .iter()
                .flat_map(|i| i.names.iter().enumerate())
                .filter(|(_, n)| n.eq_ignore_ascii_case(name))
                .map(|(i, _)| i)
                .collect();
            if found.len() != 1 {
                return Err(format!(
                    "Template command '{name}' is missing or ambiguous; no changes made"
                ));
            }
            Ok(found[0])
        };
        let mut widgets = self.page.widgets.clone();
        for w in &mut widgets {
            match w.kind {
                1 if w.action != 65535 && w.action != 255 => {
                    w.action = resolve(w.action as usize)? as u16;
                    if w.repeat && info.as_ref().unwrap().routes[w.action as usize] == 3 {
                        return Err("Macro cannot repeat".into());
                    }
                }
                2 => {
                    if w.action as usize == self.source_page {
                        w.action = page as u16;
                    } else {
                        let name = &self.pages[w.action as usize];
                        let found: Vec<_> = p
                            .pages
                            .iter()
                            .enumerate()
                            .filter(|(_, a)| a.name.eq_ignore_ascii_case(name))
                            .map(|(i, _)| i)
                            .collect();
                        if found.len() != 1 {
                            return Err(format!(
                                "Template destination '{name}' is missing or ambiguous"
                            ));
                        }
                        w.action = found[0] as u16;
                    }
                }
                8 | 9 if info.as_ref().map(|i| i.kind) != Some(1) => {
                    return Err("Activity widgets require an activity profile".into())
                }
                10 => {
                    for (i, a) in w.gesture.iter_mut().enumerate() {
                        if *a != 255 {
                            *a = resolve(*a as usize)? as u8;
                            if w.repeat && i < 4 && info.as_ref().unwrap().routes[*a as usize] == 3
                            {
                                return Err("Swipe repeat cannot use a macro".into());
                            }
                        }
                    }
                }
                _ => {}
            }
            if w.icon >= 0x8000 {
                let icon = &self.icons[(w.icon - 0x8000) as usize];
                let idx = if let Some(i) = next.icons.iter().position(|x| {
                    x.w == icon.w && x.h == icon.h && x.mask == icon.mask && x.data == icon.data
                }) {
                    i
                } else {
                    if next.icons.len() >= 16 {
                        return Err("Template exceeds the custom icon limit".into());
                    }
                    next.icons.push(icon.clone());
                    next.icons.len() - 1
                };
                w.icon = 0x8000 + idx as u16;
            }
        }
        next.pages[page].widgets = widgets; // destination title and index are stable
        next.validate_layout()?;
        // A valid source must remain transferable. Drafts may retain existing
        // unresolved actions, but never silently introduce invalid bindings.
        if p.compile().is_ok() {
            next.compile()?;
        }
        Ok(next)
    }
}
/// Built-in presets draw only from explicit keypad/nav bindings or exact
/// unique control names. No invented IR commands.
pub fn preset(p: &Project, page: usize, kind: u8) -> Result<(Project, Vec<String>)> {
    let info = layout::base_info(&p.base)?;
    if page >= p.pages.len() {
        return Err("Page not found".into());
    }
    let mut mapped = p.clone();
    crate::workspace::auto_map(&mut mapped, true)?;
    let mut widgets = Vec::new();
    let mut missing = Vec::new();
    let mut button = |label: &str, a: u8, x: u8, y: u8, w: u8, h: u8| {
        if (a as usize) < info.names.len() {
            let mut b = Widget::new(1, x, y);
            b.w = w;
            b.h = h;
            b.label = label.into();
            b.action = a as u16;
            widgets.push(b);
        } else {
            missing.push(label.into());
        }
    };
    match kind {
        0 => {
            for (i, k) in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]
                .iter()
                .enumerate()
            {
                let n = layout::KEYS.iter().position(|x| x == k).unwrap();
                button(
                    k,
                    mapped.base[40 + n],
                    if i == 9 { 11 } else { 1 + 10 * (i % 3) as u8 },
                    2 + 7 * (i / 3) as u8,
                    8,
                    6,
                );
            }
        }
        1 => {
            for (label, idx, x, y) in [
                ("Up", 0, 11, 2),
                ("Left", 1, 1, 10),
                ("OK", 2, 11, 10),
                ("Right", 3, 21, 10),
                ("Down", 4, 11, 18),
            ] {
                button(label, mapped.base[info.ext + 24 + idx], x, y, 8, 7);
            }
        }
        2 => {
            drop(button);
            let mut w = Widget::new(10, 2, 2);
            w.w = 26;
            w.h = 24;
            w.label = "Swipe / tap".into();
            for (j, n) in [0, 4, 1, 3, 2].into_iter().enumerate() {
                let a = mapped.base[info.ext + 24 + n];
                if (a as usize) < info.names.len() {
                    w.gesture[j] = a;
                } else {
                    missing.push(["Up", "Down", "Left", "Right", "OK"][j].into());
                }
            }
            w.repeat = w.gesture[..4]
                .iter()
                .all(|&a| a == 255 || !matches!(info.routes[a as usize],3 | crate::mqtt::ROUTE));
            if w.gesture.iter().any(|&a| a != 255) {
                widgets.push(w);
            }
        }
        _ => return Err("Unknown preset".into()),
    }
    if widgets.is_empty() {
        return Err("No matching command bindings. Configure keys or add commands first.".into());
    }
    let mut next = p.clone();
    next.pages[page].widgets = widgets;
    next.validate_layout()?;
    if p.compile().is_ok() {
        next.compile()?;
    }
    Ok((next, missing))
}
/// Strict dominance matches firmware swipe direction, including diagonal rejection.
pub fn gesture_direction(dx: f32, dy: f32, threshold: u8) -> Option<usize> {
    let (ax, ay, t) = (dx.abs(), dy.abs(), threshold as f32);
    if ax >= t && ax > ay {
        Some(if dx < 0. { 2 } else { 3 })
    } else if ay >= t && ay > ax {
        Some(if dy < 0. { 0 } else { 1 })
    } else {
        None
    }
}

/// Offline simulation of r0.19.0 PDP4 input. A touchpad captures its
/// contact even across its border; ordinary buttons keep strict hit cancellation.
/// The offline renderer treats the dispatcher as ready at each sample.
#[derive(Clone, Debug)]
pub struct TouchContact {
    pub widget: Widget,
    start: (f32, f32),
    anchor: (f32, f32),
    invalid: bool,
    consumed: bool,
    swiped: bool,
    step_started: bool,
    pending_dir: Option<usize>,
    pending_steps: u8,
    due: u32,
}
impl TouchContact {
    pub fn new(widget: Widget, x: f32, y: f32) -> Self {
        Self {
            widget,
            start: (x, y),
            anchor: (x, y),
            invalid: false,
            consumed: false,
            swiped: false,
            step_started: false,
            pending_dir: None,
            pending_steps: 0,
            due: 230,
        }
    }
    fn track_pad(&mut self, x: f32, y: f32) {
        let w = &self.widget;
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        if dx.abs().max(dy.abs()) >= w.threshold as f32 {
            self.swiped = true;
        }
        if !w.repeat {
            return;
        }
        let step = if self.step_started {
            w.step
        } else {
            w.threshold
        };
        let (ax, ay) = (x - self.anchor.0, y - self.anchor.1);
        if let Some(dir) = gesture_direction(ax, ay, step) {
            let distance = if dir <= 1 { ay.abs() } else { ax.abs() };
            let earned = 1 + ((distance - step as f32) / w.step.max(1) as f32) as u32;
            self.anchor = (x, y);
            self.step_started = true;
            self.swiped = true;
            if self.pending_dir != Some(dir) {
                self.pending_steps = 0;
            }
            self.pending_dir = Some(dir);
            self.pending_steps = if w.gesture[dir] == 255 {
                0
            } else {
                (self.pending_steps as u32 + earned).min(2) as u8
            };
        }
    }
    fn take_pad(&mut self) -> Option<u8> {
        if self.pending_steps == 0 {
            return None;
        }
        let a = self.widget.gesture[self.pending_dir?];
        self.pending_steps -= 1;
        self.consumed = true;
        (a != 255).then_some(a)
    }
    pub fn update(&mut self, x: f32, y: f32, elapsed: u32, inside: bool) -> Option<(u8, bool)> {
        self.update_ready(x, y, elapsed, inside, true)
    }
    pub fn update_ready(
        &mut self,
        x: f32,
        y: f32,
        elapsed: u32,
        inside: bool,
        ready: bool,
    ) -> Option<(u8, bool)> {
        if !inside && self.widget.kind != 10 {
            self.invalid = true;
        }
        if self.invalid {
            return None;
        }
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        let w = &self.widget;
        if w.kind != 10 {
            if dx.abs() > 14. || dy.abs() > 14. {
                self.invalid = true;
                return None;
            }
            if ready && w.kind == 1 && w.repeat && elapsed >= self.due {
                let repeat = self.consumed;
                self.consumed = true;
                self.due = elapsed.saturating_add(80);
                return u8::try_from(w.action)
                    .ok()
                    .filter(|&a| a != 255)
                    .map(|a| (a, repeat));
            }
            return None;
        }
        if !inside {
            self.swiped = true;
        }
        self.track_pad(x, y);
        if ready {
            self.take_pad().map(|a| (a, false))
        } else {
            None
        }
    }
    pub fn release(&self, x: f32, y: f32, elapsed: u32, inside: bool) -> Option<u8> {
        if self.invalid || (!inside && self.widget.kind != 10) {
            return None;
        }
        let (dx, dy) = (x - self.start.0, y - self.start.1);
        let w = &self.widget;
        match w.kind {
            1 if !self.consumed && dx.abs() <= 14. && dy.abs() <= 14. => {
                u8::try_from(w.action).ok().filter(|&a| a != 255)
            }
            10 => {
                if w.repeat {
                    let mut final_contact = self.clone();
                    final_contact.track_pad(x, y);
                    if let Some(a) = final_contact.take_pad() {
                        return Some(a);
                    }
                    if final_contact.step_started || final_contact.consumed {
                        return None;
                    }
                } else if let Some(g) = gesture_direction(dx, dy, w.threshold) {
                    return (w.gesture[g] != 255).then_some(w.gesture[g]);
                }
                if !inside || self.swiped || dx.abs().max(dy.abs()) >= w.threshold as f32 {
                    return None;
                }
                let g = if elapsed >= w.hold as u32 { 5 } else { 4 };
                (w.gesture[g] != 255).then_some(w.gesture[g])
            }
            _ => None,
        }
    }
    pub fn valid_release(&self, x: f32, y: f32, inside: bool) -> bool {
        !self.invalid
            && inside
            && (x - self.start.0).abs() <= 14.
            && (y - self.start.1).abs() <= 14.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::*;
    fn fixture(names: &[&str]) -> Project {
        let records = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), 0, vec![i as u8 + 1]))
            .collect::<Vec<_>>();
        let mut p = Project::from_base(&make_base("Fixture", &records).unwrap()).unwrap();
        p.pages = vec![
            Page {
                name: "Main".into(),
                widgets: vec![],
            },
            Page {
                name: "Other".into(),
                widgets: vec![],
            },
        ];
        p
    }
    fn button(x: u8, y: u8, a: u16) -> Widget {
        let mut w = Widget::new(1, x, y);
        w.w = 5;
        w.h = 5;
        w.action = a;
        w.label = "Test".into();
        w
    }
    #[test]
    fn history_groups_drag_and_clears_redo_on_new_edit() {
        let mut p = fixture(&["Power"]);
        let original = p.clone();
        let mut h = History::default();
        h.enter(Some("a"), &p);
        p.pages[0].widgets.push(button(0, 0, 0));
        h.record(&p, false);
        let inserted = p.clone();
        p.pages[0].widgets[0].x = 1;
        h.record(&p, true);
        p.pages[0].widgets[0].x = 2;
        h.record(&p, true);
        h.record(&p, false);
        assert!(h.undo(&mut p));
        assert_eq!(p, inserted);
        assert!(h.redo(&mut p));
        assert_eq!(p.pages[0].widgets[0].x, 2);
        assert!(h.undo(&mut p));
        p.name = "Changed".into();
        h.record(&p, false);
        assert!(!h.can_redo());
        assert!(h.undo(&mut p));
        assert!(h.undo(&mut p));
        assert_eq!(p, original);
        p.name = "External".into();
        h.enter(Some("a"), &p);
        assert!(!h.can_undo());
        h.enter(Some("b"), &p);
        assert!(!h.can_undo());
    }
    #[test]
    fn move_group_is_atomic_with_bounds_collision_and_relative_spacing() {
        let mut p = fixture(&["Power"]);
        p.pages[0].widgets = vec![button(0, 0, 0), button(5, 0, 0), button(15, 0, 0)];
        let selected = [0, 1].into_iter().collect();
        let original = selection(&p, 0, &selected).unwrap();
        move_group(&mut p, 0, &original, 3, 5).unwrap();
        assert_eq!((p.pages[0].widgets[0].x, p.pages[0].widgets[1].x), (3, 8));
        let previous = p.clone();
        assert!(move_group(&mut p, 0, &original, 15, 0).is_err());
        assert_eq!(p, previous);
        assert!(move_group(&mut p, 0, &original, -1, 0).is_err());
        assert_eq!(p, previous);
        assert!(move_group(&mut p, 0, &original, 0, 29).is_err());
        assert_eq!(p, previous);
        p.compile().unwrap();
    }
    #[test]
    fn duplicate_preserves_spacing_and_refuses_full_page() {
        let mut p = fixture(&["Power"]);
        let a = button(0, 0, 0);
        let b = button(5, 0, 0);
        p.pages[0].widgets = vec![a.clone(), b.clone()];
        let indices = insert_group(&mut p, 0, &[a, b]).unwrap();
        assert_eq!(indices, [2, 3].into_iter().collect());
        assert_eq!(p.pages[0].widgets[3].x - p.pages[0].widgets[2].x, 5);
        p.compile().unwrap();
        remove_group(&mut p, 0, &indices).unwrap();
        assert_eq!(p.pages[0].widgets.len(), 2);
        let blank = Widget::new(3, 0, 0);
        p.pages[0].widgets = vec![blank.clone(); 32];
        let old = p.clone();
        assert!(insert_group(&mut p, 0, &[blank]).is_err());
        assert_eq!(p, old);
    }
    #[test]
    fn clipboard_pastes_same_binding_set_after_appending_page_but_rejects_changed_base() {
        let mut p = fixture(&["Power"]);
        p.pages[0].widgets = vec![button(0, 0, 0)];
        let c = Clipboard::copy("one", &p, 0, &[0].into_iter().collect()).unwrap();
        p.pages.push(Page {
            name: "New".into(),
            widgets: vec![],
        });
        c.paste("one", &mut p, 2).unwrap();
        assert_eq!(p.pages[2].widgets[0].action, 0);
        assert!(c.paste("other", &mut p, 1).is_err());
        p.base[40] = 0;
        assert!(c.paste("one", &mut p, 1).is_err());
        assert!(p.pages[1].widgets.is_empty());
    }
    #[test]
    fn template_rebinds_commands_pages_and_icons_without_copying_signal_payloads() {
        let mut p = fixture(&["Power", "OK"]);
        let icon = Icon {
            name: "Solid".into(),
            w: 16,
            h: 16,
            mask: false,
            data: vec![1; 512],
        };
        p.icons.push(icon.clone());
        let mut a = button(0, 0, 0);
        a.icon = 0x8000;
        let mut link = Widget::new(2, 5, 0);
        link.w = 5;
        link.h = 5;
        link.action = 1;
        link.label = "Other".into();
        let mut pad = Widget::new(10, 0, 5);
        pad.gesture[4] = 1;
        p.pages[0].widgets = vec![a, link, pad];
        p.compile().unwrap();
        let template = Template::capture(&p, 0).unwrap();
        let t = Template::decode(&serde_json::to_vec(&template).unwrap()).unwrap();
        let mut target = fixture(&["OK", "Power"]);
        target.icons.push(Icon {
            data: vec![2; 512],
            ..icon.clone()
        });
        target.pages.swap(0, 1);
        let before = target.clone();
        let r = t.apply(&target, 1).unwrap();
        assert_eq!(r.base, before.base);
        assert_eq!(r.pages[0], before.pages[0]);
        assert_eq!(r.pages[1].widgets[0].action, 1);
        assert_eq!(r.pages[1].widgets[0].icon, 0x8001);
        assert_eq!(r.pages[1].widgets[1].action, 0);
        assert_eq!(r.pages[1].widgets[2].gesture[4], 0);
        assert_eq!(r.icons[1], icon);
        r.compile().unwrap();
    }
    #[test]
    fn template_rejects_missing_or_ambiguous_actions_without_touching_target() {
        let mut p = fixture(&["Power"]);
        p.pages[0].widgets.push(button(0, 0, 0));
        let t = Template::capture(&p, 0).unwrap();
        for names in [&["OK"][..], &["Power", "POWER"][..]] {
            let target = fixture(names);
            let old = target.clone();
            assert!(t.apply(&target, 0).is_err());
            assert_eq!(target, old);
        }
    }
    #[test]
    fn preset_uses_real_assignments_and_preserves_base() {
        let p = fixture(&["Up", "Down", "OK"]);
        let (next, missing) = preset(&p, 0, 2).unwrap();
        assert_eq!(next.base, p.base);
        assert_eq!(missing, vec!["Left", "Right"]);
        assert_eq!(next.pages[0].widgets[0].gesture, [0, 1, 255, 255, 2, 255]);
        next.compile().unwrap();
        assert!(preset(&p, 0, 0).is_err());
    }
    #[test]
    fn arrangement_is_atomic_and_grid_aligned() {
        let mut p = fixture(&["A"]);
        p.pages[0].widgets = vec![button(0, 0, 0), button(10, 1, 0), button(24, 3, 0)];
        let ids = [0, 1, 2].into_iter().collect();
        arrange(&mut p, 0, &ids, None, Arrange::Top).unwrap();
        assert!(p.pages[0].widgets.iter().all(|w| w.y == 0));
        arrange(&mut p, 0, &ids, None, Arrange::SpaceHorizontal).unwrap();
        assert_eq!(
            p.pages[0].widgets.iter().map(|w| w.x).collect::<Vec<_>>(),
            vec![0, 12, 24]
        );
        let before = p.clone();
        assert!(arrange(&mut p, 0, &ids, None, Arrange::Left).is_err());
        assert_eq!(p, before);
        p.pages[0].widgets[0].w = 9;
        arrange(
            &mut p,
            0,
            &[0, 1].into_iter().collect(),
            Some(0),
            Arrange::Width,
        )
        .unwrap();
        assert_eq!(p.pages[0].widgets[1].w, 9);
        let before = p.clone();
        assert!(arrange(
            &mut p,
            0,
            &[0, 2].into_iter().collect(),
            Some(0),
            Arrange::Width
        )
        .is_err());
        assert_eq!(p, before);
    }
    #[test]
    fn page_copy_and_reorder_preserve_link_identity_and_initial_page() {
        let mut p = fixture(&["A"]);
        let mut link = Widget::new(2, 0, 0);
        link.action = 1;
        p.pages[0].widgets.push(link.clone());
        p.pages[1].widgets.push(link);
        p.initial = 1;
        let new = duplicate_page(&mut p, 1).unwrap();
        assert_eq!(new, 2);
        assert_eq!(p.pages[2].widgets[0].action, 2);
        reorder_page(&mut p, 2, 0).unwrap();
        assert_eq!(p.pages[0].widgets[0].action, 0);
        assert_eq!(p.pages[1].name, "Main");
        assert_eq!(p.pages[1].widgets[0].action, 2);
        assert_eq!(p.initial, 2);
        assert_eq!(p.pages[2].name, "Other");
        p.compile().unwrap();
    }
    #[test]
    fn r019_pad_capture_fast_flick_and_pending_steps() {
        let mut w = Widget::new(10, 0, 0);
        w.gesture = [0, 1, 2, 3, 4, 5];
        w.repeat = true;
        let mut c = TouchContact::new(w.clone(), 100., 100.);
        // Cross the original bounds, retain the captured gesture, and drain at most two steps.
        assert_eq!(c.update_ready(100., 10., 20, false, false), None);
        assert_eq!(c.update(100., 10., 21, false), Some((0, false)));
        assert_eq!(c.release(100., 10., 22, false), Some(0));
        let mut c = TouchContact::new(w.clone(), 100., 100.);
        assert_eq!(c.update(100., 180., 20, true), Some((1, false)));
        // Definite reversal discards prior pending movement.
        assert_eq!(c.update(100., 150., 21, true), Some((0, false)));
        assert_eq!(c.release(100., 150., 22, true), None);
        let c = TouchContact::new(w, 100., 100.);
        assert_eq!(c.release(100., 130., 30, false), Some(1));
    }
    #[test]
    fn touch_contact_matches_swipe_tap_long_repeat_and_cancel() {
        let mut w = Widget::new(10, 0, 0);
        w.gesture = [0, 1, 2, 3, 4, 5];
        let c = TouchContact::new(w.clone(), 40., 40.);
        assert_eq!(c.release(40., 40., 100, true), Some(4));
        assert_eq!(c.release(40., 40., 500, true), Some(5));
        assert_eq!(c.release(56., 56., 100, true), None);
        assert_eq!(c.release(58., 40., 100, true), Some(3));
        let mut c = TouchContact::new(w.clone(), 40., 40.);
        c.update(80., 40., 100, false);
        assert_eq!(c.release(40., 40., 150, true), None);
        w.repeat = true;
        let mut c = TouchContact::new(w, 40., 40.);
        assert_eq!(c.update(56., 40., 50, true), Some((3, false)));
        assert_eq!(c.update(75., 40., 100, true), None);
        assert_eq!(c.update(80., 40., 110, true), Some((3, false)));
        assert_eq!(c.release(80., 40., 120, true), None);
        let mut w = button(0, 0, 0);
        w.repeat = true;
        let mut c = TouchContact::new(w, 1., 1.);
        assert_eq!(c.update(1., 1., 229, true), None);
        assert_eq!(c.update(1., 1., 230, true), Some((0, false)));
        assert_eq!(c.update(1., 1., 310, true), Some((0, true)));
        assert_eq!(c.release(1., 1., 311, true), None);
    }
}

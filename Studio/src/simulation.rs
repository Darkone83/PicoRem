//! PC-only behavioral preview, using the actual packed command and macro records.
//! No transport, I/O, radio or hardware dependencies.
use crate::{
    layout::{self, Project},
    u16le, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HoldPolicy {
    pub repeat: bool,
    pub delay_ms: u16,
    pub interval_ms: u16,
}
impl Default for HoldPolicy {
    fn default() -> Self {
        Self {
            repeat: false,
            delay_ms: 400,
            interval_ms: 150,
        }
    }
}
impl HoldPolicy {
    pub fn from_legacy(v: &Value) -> Result<Self> {
        let number = |key: &str, default: u16| -> Result<u16> {
            match v.get(key) {
                Some(n) => n
                    .as_u64()
                    .filter(|n| (100..=5000).contains(n))
                    .map(|n| n as u16)
                    .ok_or_else(|| format!("Invalid hold {key}")),
                None => Ok(default),
            }
        };
        let repeat = match v["mode"].as_str() {
            Some("repeat") => true,
            Some("once") | None => false,
            _ => return Err("Invalid hold mode".into()),
        };
        Ok(Self {
            repeat,
            delay_ms: number("delay_ms", 400)?,
            interval_ms: number("interval_ms", 150)?,
        })
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerPolicy {
    pub dim: u32,
    pub sleep: u32,
    pub dormant: u32,
}
impl Default for PowerPolicy {
    fn default() -> Self {
        Self {
            dim: 10,
            sleep: 30,
            dormant: 60,
        }
    }
}
impl PowerPolicy {
    pub fn from_legacy(v: &Value) -> Self {
        let get = |key: &str, default| {
            v[key]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(default)
        };
        Self {
            dim: get("dim_seconds", 10),
            sleep: get("sleep_seconds", 30),
            dormant: get("dormant_seconds", 60),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerState {
    Awake,
    Dim,
    Sleep,
    Dormant,
}
#[derive(Clone, Debug)]
struct Pending {
    at: u64,
    message: String,
}
#[derive(Clone, Debug)]
struct Held {
    next: u64,
    interval: u64,
    message: String,
    label: String,
}
#[derive(Clone, Debug)]
pub struct Simulator {
    pub now: u64,
    pub power: PowerState,
    pub events: VecDeque<String>,
    last_input: u64,
    activity: Option<Project>,
    target: Option<Project>,
    transitioning: bool,
    activity_steps: VecDeque<Pending>,
    control_steps: VecDeque<Pending>,
    held: Option<Held>,
}
impl Default for Simulator {
    fn default() -> Self {
        Self {
            now: 0,
            power: PowerState::Awake,
            events: VecDeque::new(),
            last_input: 0,
            activity: None,
            target: None,
            transitioning: false,
            activity_steps: VecDeque::new(),
            control_steps: VecDeque::new(),
            held: None,
        }
    }
}
impl Simulator {
    fn event(&mut self, text: impl AsRef<str>) {
        self.events
            .push_back(format!("{:>8} ms · {}", self.now, text.as_ref()));
        if self.events.len() > 500 {
            self.events.pop_front();
        }
    }
    fn wake(&mut self, touch: bool) -> bool {
        let awake_only = touch && matches!(self.power, PowerState::Sleep | PowerState::Dormant);
        if self.power != PowerState::Awake {
            self.event(format!("Wake from {:?}", self.power))
        }
        self.power = PowerState::Awake;
        self.last_input = self.now;
        !awake_only
    }
    fn command(p: &Project, index: u8) -> Result<String> {
        let i = layout::base_info(&p.base)?;
        let name = i.names.get(index as usize).ok_or("Unassigned command")?;
        let route = match i.routes[index as usize] {
            0 => "IR",
            1 => "UDP",
            2 => "BLE GATT",
            4 => "BLE HID",
            5 => "MQTT",
            _ => return Err("Expected a leaf command".into()),
        };
        Ok(format!("{} / {} [{route}]", p.name, name))
    }
    pub fn press(
        &mut self,
        p: &Project,
        label: &str,
        index: u8,
        touch: bool,
        hold: HoldPolicy,
    ) -> Result<()> {
        self.release();
        if !self.wake(touch) {
            self.event(format!("{label}: wake only"));
            return Ok(());
        }
        if !touch && self.transitioning {
            self.cancel_activity()
        }
        if index == 255 {
            self.event(format!("{label}: unassigned"));
            return Ok(());
        }
        let i = layout::base_info(&p.base)?;
        let route = *i.routes.get(index as usize).ok_or("Invalid command")?;
        if route == 3 {
            let o = i.offsets[index as usize];
            let len = u16le(&p.base, o + 24) as usize;
            let mut at = self
                .control_steps
                .back()
                .map_or(self.now, |x| x.at.max(self.now));
            for v in p.base[o + 28..o + 28 + len].chunks_exact(3) {
                at += u16le(v, 1) as u64;
                self.control_steps.push_back(Pending {
                    at,
                    message: format!("{label}: macro {}", Self::command(p, v[0])?),
                });
            }
            self.advance(0, PowerPolicy::default());
        } else {
            let message = format!("{label}: {}", Self::command(p, index)?);
            self.event(&message);
            if hold.repeat && route != crate::mqtt::ROUTE {
                self.held = Some(Held {
                    next: self.now + hold.delay_ms.clamp(100, 5000) as u64,
                    interval: hold.interval_ms.clamp(100, 5000) as u64,
                    message,
                    label: label.into(),
                });
            }
        }
        Ok(())
    }
    pub fn release(&mut self) {
        if let Some(h) = self.held.take() {
            self.event(format!("{}: release", h.label));
            self.last_input = self.now;
        }
    }
    pub fn cancel_activity(&mut self) {
        if self.transitioning {
            self.activity_steps.clear();
            self.target = None;
            self.activity = None;
            self.transitioning = false;
            self.event("Activity cancelled");
        }
    }
    pub fn running(&self) -> Option<&str> {
        self.activity.as_ref().map(|p| p.name.as_str())
    }
    pub fn transitioning(&self) -> bool {
        self.transitioning
    }
    pub fn start_activity(&mut self, p: &Project) -> Result<()> {
        if layout::base_info(&p.base)?.kind != 1 {
            return Err("Select an activity".into());
        }
        if !self.transitioning && self.activity.as_ref().is_some_and(|a| a.base == p.base) {
            return Ok(());
        }
        self.cancel_activity();
        self.release();
        self.control_steps.clear();
        self.wake(false);
        self.event(format!("Start activity {}", p.name));
        self.schedule(Some(p.clone()))
    }
    pub fn stop_activity(&mut self) -> Result<()> {
        if self.transitioning {
            self.cancel_activity();
            return Ok(());
        }
        if self.activity.is_none() {
            return Ok(());
        }
        self.release();
        self.control_steps.clear();
        self.wake(false);
        self.event("End activity");
        self.schedule(None)
    }
    fn schedule(&mut self, target: Option<Project>) -> Result<()> {
        let tags = |p: &Project| -> Result<BTreeSet<[u8; 8]>> {
            let (a, b) = layout::activity_steps(&p.base)?;
            let x: BTreeSet<_> = a
                .iter()
                .map(|s| s.retain)
                .filter(|t| *t != [0; 8])
                .collect();
            let y: BTreeSet<_> = b.iter().map(|s| s.retain).collect();
            Ok(x.intersection(&y).copied().collect())
        };
        let shared = match (&self.activity, &target) {
            (Some(a), Some(b)) => tags(a)?.intersection(&tags(b)?).copied().collect(),
            _ => BTreeSet::new(),
        };
        let mut at = self.now;
        let mut queue = VecDeque::new();
        for (p, start) in [(self.activity.as_ref(), false), (target.as_ref(), true)] {
            if let Some(p) = p {
                let (begin, end) = layout::activity_steps(&p.base)?;
                for s in if start { begin } else { end } {
                    at += s.delay_ms as u64;
                    let message = if shared.contains(&s.retain) {
                        format!("Retained shared equipment: {}", p.name)
                    } else {
                        format!(
                            "{}: {}",
                            if start { "Startup" } else { "Shutdown" },
                            Self::command(p, s.command)?
                        )
                    };
                    queue.push_back(Pending { at, message });
                }
            }
        }
        self.activity = None;
        self.target = target;
        self.activity_steps = queue;
        self.transitioning = true;
        self.advance(0, PowerPolicy::default());
        Ok(())
    }
    pub fn advance(&mut self, ms: u32, prefs: PowerPolicy) {
        let end = self.now + ms.min(120000) as u64;
        loop {
            let a = self.activity_steps.front().map_or(u64::MAX, |v| v.at);
            let c = self.control_steps.front().map_or(u64::MAX, |v| v.at);
            let h = self.held.as_ref().map_or(u64::MAX, |v| v.next);
            let at = a.min(c).min(h);
            if at > end {
                break;
            }
            self.now = at;
            self.last_input = at;
            if c <= a && c <= h {
                let v = self.control_steps.pop_front().unwrap();
                self.event(v.message)
            } else if a <= h {
                let v = self.activity_steps.pop_front().unwrap();
                self.event(v.message)
            } else if let Some(held) = self.held.as_mut() {
                let msg = format!("Repeat {}", held.message);
                held.next += held.interval;
                self.event(msg)
            }
        }
        if self.transitioning && self.activity_steps.is_empty() {
            self.activity = self.target.take();
            self.transitioning = false;
            self.event("Activity complete");
        }
        self.now = end;
        if self.held.is_some() || !self.activity_steps.is_empty() || !self.control_steps.is_empty()
        {
            self.last_input = end;
            return;
        }
        let elapsed = end - self.last_input;
        let mut state = PowerState::Awake;
        for (s, t) in [
            (PowerState::Dim, prefs.dim),
            (PowerState::Sleep, prefs.sleep),
            (PowerState::Dormant, prefs.dormant),
        ] {
            if t != 0 && elapsed >= t as u64 * 1000 {
                state = s
            }
        }
        if state != self.power {
            self.power = state;
            self.event(format!("Power: {state:?}"))
        }
    }
}

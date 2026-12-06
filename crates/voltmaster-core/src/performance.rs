//! Sample-offset, last-note-priority rendering. All note storage is reserved before processing.
use crate::calibration::{CalibrationTable, MusicalPitch};

#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub struct Address {
    pub channel: i16,
    pub key: i16,
    pub id: i32,
}
impl Address {
    fn matches(self, held: Self) -> bool {
        (self.channel == -1 || self.channel == held.channel)
            && (self.key == -1 || self.key == held.key)
            && (self.id == -1 || self.id == held.id)
    }
}
#[derive(Debug, Copy, Clone)]
pub enum NoteEvent {
    On(Address),
    Off(Address),
    MidiOn(u8, u8),
    MidiOff(u8, u8),
    Tune(Address, f64),
    Bend(u8, u16),
}
#[derive(Copy, Clone, Default)]
struct Held {
    address: Address,
    tuning: f64,
    native: bool,
}

pub struct Performance {
    held: Vec<Held>,
    onset_tuning: Vec<(Address, f64)>,
    ended: Vec<(usize, Address)>,
    bend: [f64; 16],
    level: f32,
}
impl Default for Performance {
    fn default() -> Self {
        Self {
            held: Vec::with_capacity(2048),
            onset_tuning: Vec::with_capacity(2048),
            ended: Vec::with_capacity(2048),
            bend: [0.; 16],
            level: 0.,
        }
    }
}
impl Performance {
    pub fn reset(&mut self) {
        for n in self.held.iter().filter(|n| n.native) {
            queue_end(&mut self.ended, 0, n.address);
        }
        self.held.clear();
        self.onset_tuning.clear();
        self.bend.fill(0.);
        self.level = 0.;
    }
    pub fn current_key(&self) -> Option<u8> {
        self.held.last().map(|n| n.address.key as u8)
    }
    pub fn render(
        &mut self,
        table: Option<&CalibrationTable>,
        out: &mut [f32],
        events: impl IntoIterator<Item = (usize, NoteEvent)>,
    ) {
        self.render_with_ends(table, out, events, |_, _| true);
    }
    /// Send native CLAP voice completions after resolving retriggers in this block.
    /// A full host event buffer can retry a completion in the following block.
    pub fn render_with_ends(
        &mut self,
        table: Option<&CalibrationTable>,
        out: &mut [f32],
        events: impl IntoIterator<Item = (usize, NoteEvent)>,
        mut send_end: impl FnMut(usize, Address) -> bool,
    ) {
        self.onset_tuning.clear();
        if table.is_none() {
            self.reset();
        }
        let mut start = 0;
        for (offset, event) in events {
            if offset >= out.len() || offset < start {
                continue;
            }
            out[start..offset].fill(self.level);
            if offset != start {
                self.onset_tuning.clear();
            }
            if table.is_some() {
                self.apply(event, offset);
            } else if let NoteEvent::On(a) = event {
                queue_end(&mut self.ended, offset, a);
            }
            if let (Some(note), Some(table)) = (self.held.last(), table) {
                let pitch = f64::from(note.address.key)
                    + note.tuning
                    + self.bend[note.address.channel as usize];
                if let Ok(pitch) = MusicalPitch::new(pitch) {
                    self.level = table.output_at(pitch).get();
                }
            }
            start = offset;
        }
        out[start..].fill(self.level);
        let held = &self.held;
        self.ended.retain_mut(|(offset, a)| {
            if held.iter().any(|n| n.native && a.matches(n.address)) || send_end(*offset, *a) {
                false
            } else {
                *offset = 0;
                true
            }
        });
    }
    fn apply(&mut self, event: NoteEvent, offset: usize) {
        match event {
            NoteEvent::On(a) if (0..16).contains(&a.channel) && (0..128).contains(&a.key) => {
                if a.id >= 0 {
                    self.held.retain(|n| !n.native || n.address != a);
                }
                let tuning = self
                    .onset_tuning
                    .iter()
                    .rev()
                    .find(|(target, _)| target.matches(a))
                    .map_or(0., |(_, v)| *v);
                self.hold(
                    Held {
                        address: a,
                        tuning,
                        native: true,
                    },
                    offset,
                );
            }
            NoteEvent::MidiOn(channel, key) if channel < 16 && key < 128 => {
                self.hold(
                    Held {
                        address: Address {
                            channel: channel.into(),
                            key: key.into(),
                            id: -1,
                        },
                        tuning: 0.,
                        native: false,
                    },
                    offset,
                );
            }
            NoteEvent::Off(a) => {
                let ends = &mut self.ended;
                self.held.retain(|n| {
                    let remove = a.matches(n.address);
                    if remove && n.native {
                        queue_end(ends, offset, n.address);
                    }
                    !remove
                });
            }
            NoteEvent::MidiOff(channel, key) => {
                if let Some(i) = self.held.iter().position(|n| {
                    n.address.channel == i16::from(channel)
                        && n.address.key == i16::from(key)
                        && !n.native
                }) {
                    self.held.remove(i);
                }
            }
            NoteEvent::Tune(a, value) if value.is_finite() => {
                self.onset_tuning.retain(|(target, _)| *target != a);
                if self.onset_tuning.len() == self.onset_tuning.capacity() {
                    self.onset_tuning.remove(0);
                }
                self.onset_tuning.push((a, value));
                for n in self.held.iter_mut().filter(|n| a.matches(n.address)) {
                    n.tuning = value;
                }
            }
            NoteEvent::Bend(channel, value) if channel < 16 && value < 16384 => {
                let delta = f64::from(value) - 8192.;
                self.bend[channel as usize] = 2. * delta / if delta < 0. { 8192. } else { 8191. };
            }
            _ => {}
        }
    }
    fn hold(&mut self, note: Held, offset: usize) {
        if self.held.len() == self.held.capacity() {
            let old = self.held.remove(0);
            if old.native {
                queue_end(&mut self.ended, offset, old.address);
            }
        }
        self.held.push(note);
    }
}
fn queue_end(ended: &mut Vec<(usize, Address)>, offset: usize, address: Address) {
    if let Some(i) = ended.iter().position(|(_, a)| *a == address) {
        ended.remove(i);
    }
    if ended.len() == ended.capacity() {
        ended.remove(0);
    }
    ended.push((offset, address));
}

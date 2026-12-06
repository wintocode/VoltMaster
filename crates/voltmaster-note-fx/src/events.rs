use clack_plugin::{
    events::{event_types::*, spaces::CoreEventSpace},
    prelude::*,
};
use std::sync::atomic::Ordering::Release;
use voltmaster_link::musical::{AudioControl, Drive};

#[derive(Clone, Copy)]
struct Voice {
    id: Pckn,
    tuning: f64,
    midi: bool,
    release: bool,
}
#[derive(Clone, Copy)]
struct Channel {
    wheel: u16,
    range: f64,
    rpn: [u8; 2],
    cents: u8,
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            wheel: 8192,
            range: 2.,
            rpn: [127; 2],
            cents: 0,
        }
    }
}
impl Channel {
    fn bend(self) -> f64 {
        let d = f64::from(self.wheel) - 8192.;
        self.range * d / if d < 0. { 8192. } else { 8191. }
    }
}
const CARRIER: u16 = 64;
pub struct Playing {
    voices: Vec<Voice>,
    before: Vec<(Pckn, f64)>,
    channels: [Channel; 16],
    zones: [u8; 2],
    next_id: u32,
    version: u64,
    drive: Drive,
    elapsed: u64,
    at: u64,
    drive_pending: bool,
    carrier: bool,
    release_carrier: bool,
}
impl Default for Playing {
    fn default() -> Self {
        Self {
            voices: Vec::with_capacity(256),
            before: Vec::with_capacity(256),
            channels: [Channel::default(); 16],
            zones: [0; 2],
            next_id: 0x1000,
            version: 0,
            drive: Drive::default(),
            elapsed: 0,
            at: 0,
            drive_pending: false,
            carrier: false,
            release_carrier: false,
        }
    }
}
impl Playing {
    fn carrier() -> Pckn {
        Pckn::new(0u16, 0u16, CARRIER, 0x564du32)
    }
    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.release = true;
        }
        self.release_carrier |= self.carrier;
        self.channels.fill(Channel::default());
        self.zones = [0; 2];
        self.before.clear();
    }
    fn release_pending(&mut self, out: &mut OutputEvents) -> bool {
        self.voices
            .retain(|v| !v.release || out.try_push(NoteOffEvent::new(0, v.id, 0.)).is_err());
        if self.release_carrier
            && out
                .try_push(NoteOffEvent::new(0, Self::carrier(), 0.))
                .is_ok()
        {
            self.carrier = false;
            self.release_carrier = false;
        }
        !self.release_carrier && !self.voices.iter().any(|v| v.release)
    }
    fn trial(&mut self, audio: &AudioControl, rate: u32, frames: u32, out: &mut OutputEvents) {
        if !self.drive.gate {
            if self.carrier {
                self.release_carrier = true;
                if !self.release_pending(out) {
                    return;
                }
            }
            audio.finished.store(self.drive.serial, Release);
            return;
        }
        if !self.carrier {
            if out
                .try_push(NoteOnEvent::new(0, Self::carrier(), 0.75))
                .is_err()
            {
                return;
            }
            self.carrier = true;
        }
        let duration = (self.drive.seconds * f64::from(rate)).round() as u64;
        let end = self.elapsed + u64::from(frames);
        while self.drive_pending && self.at < end {
            let fraction = if duration == 0 {
                1.
            } else {
                (self.at as f64 / duration as f64).min(1.)
            };
            let pitch = self.drive.from + fraction * (self.drive.to - self.drive.from);
            if out
                .try_push(NoteExpressionEvent::new(
                    self.at.saturating_sub(self.elapsed) as u32,
                    Self::carrier(),
                    NoteExpressionType::Tuning,
                    pitch - f64::from(CARRIER),
                ))
                .is_err()
            {
                // An unheard ramp must never be used for fitting a correction.
                audio.interruption.fetch_add(1, Release);
                return;
            }
            if self.at == 0 {
                audio.started.store(self.drive.serial, Release);
            }
            if self.at >= duration {
                self.drive_pending = false;
                audio.finished.store(self.drive.serial, Release);
            } else {
                self.at = (self.at + u64::from((rate / 500).max(1))).min(duration);
            }
        }
        self.elapsed = end;
    }
    fn pitch(&self, v: Voice) -> f64 {
        let ch = v.id.raw_channel() as usize;
        let zone = if v.midi && ch > 0 && ch <= usize::from(self.zones[0]) {
            self.channels[0].bend()
        } else if v.midi && ch < 15 && ch >= 15 - usize::from(self.zones[1]) {
            self.channels[15].bend()
        } else {
            0.
        };
        f64::from(v.id.raw_key())
            + v.tuning
            + if v.midi {
                self.channels[ch].bend() + zone
            } else {
                0.
            }
    }
    fn tune(&self, v: Voice, time: u32, audio: &AudioControl, out: &mut OutputEvents) -> bool {
        let Some(cmd) = audio.corrected_pitch(self.pitch(v)) else {
            return false;
        };
        out.try_push(NoteExpressionEvent::new(
            time,
            v.id,
            NoteExpressionType::Tuning,
            cmd - f64::from(v.id.raw_key()),
        ))
        .is_ok()
    }
    fn trigger(
        &mut self,
        id: Pckn,
        velocity: f64,
        midi: bool,
        t: u32,
        audio: &AudioControl,
        out: &mut OutputEvents,
    ) {
        if !(0..16).contains(&id.raw_channel())
            || !(0..128).contains(&id.raw_key())
            || id.raw_port_index() != 0
            || self.voices.len() >= self.voices.capacity()
        {
            return;
        }
        let tuning = self
            .before
            .iter()
            .rev()
            .find(|(p, _)| p.matches(&id))
            .map_or(0., |v| v.1);
        let mut v = Voice {
            id,
            tuning,
            midi,
            release: false,
        };
        if audio.corrected_pitch(self.pitch(v)).is_none() {
            return;
        }
        if out.try_push(NoteOnEvent::new(t, id, velocity)).is_ok() {
            v.release = !self.tune(v, t, audio, out);
            self.voices.push(v);
        }
    }
    fn release(
        &mut self,
        id: Pckn,
        t: u32,
        velocity: f64,
        choke: bool,
        midi: bool,
        out: &mut OutputEvents,
    ) {
        let mut released = false;
        self.voices.retain_mut(|v| {
            if v.midi != midi || !v.id.matches(&id) || (midi && released) {
                return true;
            }
            released = true;
            let delivered = if choke {
                out.try_push(NoteChokeEvent::new(t, v.id)).is_ok()
            } else {
                out.try_push(NoteOffEvent::new(t, v.id, velocity)).is_ok()
            };
            v.release = !delivered;
            !delivered
        });
    }
    fn midi(&mut self, event: &MidiEvent, t: u32, audio: &AudioControl, out: &mut OutputEvents) {
        if event.port_index() != 0 {
            return;
        }
        let [byte, x, y] = event.data();
        let ch = usize::from(byte & 15);
        if x > 127 || y > 127 {
            return;
        }
        let id = Pckn::from_raw(0, ch as i16, i16::from(x), -1);
        match byte >> 4 {
            9 if y > 0 => {
                self.next_id = (self.next_id + 1) & 0x3fff_ffff;
                self.trigger(
                    Pckn::from_raw(0, ch as i16, i16::from(x), self.next_id as i32),
                    f64::from(y) / 127.,
                    true,
                    t,
                    audio,
                    out,
                );
                return;
            }
            8 | 9 => {
                self.release(id, t, f64::from(y) / 127., false, true, out);
                return;
            }
            14 => self.channels[ch].wheel = u16::from(x) | (u16::from(y) << 7),
            11 => match x {
                101 => {
                    self.channels[ch].rpn[0] = y;
                    return;
                }
                100 => {
                    self.channels[ch].rpn[1] = y;
                    return;
                }
                6 if self.channels[ch].rpn == [0, 6] && (ch == 0 || ch == 15) => {
                    let count = y.min(15);
                    self.zones[usize::from(ch == 15)] = count;
                    for i in 1..=usize::from(count) {
                        let member = if ch == 0 { i } else { 15 - i };
                        self.channels[member].range = 48.;
                    }
                }
                6 if self.channels[ch].rpn == [0, 0] => {
                    self.channels[ch].range =
                        f64::from(y) + f64::from(self.channels[ch].cents) / 100.
                }
                38 if self.channels[ch].rpn == [0, 0] => {
                    self.channels[ch].cents = y.min(99);
                    self.channels[ch].range =
                        self.channels[ch].range.floor() + f64::from(y.min(99)) / 100.;
                }
                120 | 123 => {
                    let dest = Pckn::from_raw(0, ch as i16, -1, -1);
                    for v in &mut self.voices {
                        if v.id.matches(&dest) {
                            v.release = true;
                        }
                    }
                    return;
                }
                74 => {
                    for v in &self.voices {
                        if v.id.raw_channel() == ch as i16 {
                            let _ = out.try_push(NoteExpressionEvent::new(
                                t,
                                v.id,
                                NoteExpressionType::Brightness,
                                f64::from(y) / 127.,
                            ));
                        }
                    }
                    return;
                }
                _ => return,
            },
            10 | 13 => {
                for v in &self.voices {
                    if v.id.raw_channel() == ch as i16
                        && (byte >> 4 == 13 || v.id.raw_key() == i16::from(x))
                    {
                        let _ = out.try_push(NoteExpressionEvent::new(
                            t,
                            v.id,
                            NoteExpressionType::Pressure,
                            f64::from(if byte >> 4 == 13 { x } else { y }) / 127.,
                        ));
                    }
                }
                return;
            }
            _ => return,
        }
        for v in &self.voices {
            if v.midi {
                self.tune(*v, t, audio, out);
            }
        }
    }
    pub fn process(&mut self, audio: &AudioControl, rate: u32, frames: u32, events: Events) {
        let ver = audio.version();
        if ver != self.version {
            self.reset();
            self.version = ver;
        }
        if let Some(d) = audio.command()
            && d.serial != self.drive.serial
        {
            self.drive = d;
            self.elapsed = 0;
            self.at = 0;
            self.drive_pending = true;
            if d.gate {
                for v in &mut self.voices {
                    v.release = true;
                }
            } else {
                self.release_carrier = self.carrier;
            }
        }
        if !self.release_pending(events.output) {
            return;
        }
        if self.drive.gate || self.carrier {
            self.trial(audio, rate, frames, events.output);
            return;
        }
        self.before.clear();
        let mut last_t = 0;
        for raw in events.input.iter() {
            let t = raw.header().time();
            if t >= frames {
                continue;
            }
            if t != last_t {
                self.before.clear();
                last_t = t;
            }
            match raw.as_core_event() {
                Some(CoreEventSpace::NoteOn(n)) => {
                    self.trigger(n.pckn(), n.velocity(), false, t, audio, events.output)
                }
                Some(CoreEventSpace::NoteOff(n)) => {
                    self.release(n.pckn(), t, n.velocity(), false, false, events.output)
                }
                Some(CoreEventSpace::NoteChoke(n)) => {
                    self.release(n.pckn(), t, 0., true, false, events.output)
                }
                Some(CoreEventSpace::NoteExpression(e))
                    if e.expression_type() == Some(NoteExpressionType::Tuning)
                        && e.value().is_finite() =>
                {
                    if self.before.len() < self.before.capacity() {
                        self.before.push((e.pckn(), e.value()));
                    }
                    for i in 0..self.voices.len() {
                        if e.pckn().matches(&self.voices[i].id) {
                            self.voices[i].tuning = e.value();
                            if !self.tune(self.voices[i], t, audio, events.output) {
                                self.voices[i].release = true;
                            }
                        }
                    }
                }
                Some(CoreEventSpace::NoteExpression(e))
                    if self.voices.iter().any(|v| e.pckn().matches(&v.id)) =>
                {
                    let _ = events.output.try_push(raw);
                }
                Some(CoreEventSpace::Midi(m)) => self.midi(m, t, audio, events.output),
                _ => {}
            }
        }
        audio.set_target(self.voices.last().map(|v| self.pitch(*v)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clack_plugin::events::io::EventBuffer;
    use std::sync::atomic::Ordering::Acquire;

    #[test]
    fn calibration_sweeps_one_held_carrier_and_releases_it_without_input_notes() {
        let audio = AudioControl::default();
        let mut playing = Playing {
            drive: Drive {
                serial: 2,
                gate: true,
                from: 36.,
                to: 96.,
                seconds: 1.,
            },
            drive_pending: true,
            ..Playing::default()
        };
        let mut buffer = EventBuffer::new();
        let mut note_ons = 0;
        let mut pitches = Vec::new();
        for block in 0..48u32 {
            buffer.clear();
            playing.trial(
                &audio,
                48000,
                1024,
                &mut OutputEvents::from_buffer(&mut buffer),
            );
            for event in buffer.iter() {
                match event.as_core_event().unwrap() {
                    CoreEventSpace::NoteOn(on) => {
                        assert_eq!(on.pckn(), Playing::carrier());
                        note_ons += 1;
                    }
                    CoreEventSpace::NoteExpression(expression) => {
                        assert_eq!(expression.pckn(), Playing::carrier());
                        assert_eq!(
                            expression.expression_type(),
                            Some(NoteExpressionType::Tuning)
                        );
                        pitches.push((
                            block * 1024 + event.header().time(),
                            expression.value() + f64::from(CARRIER),
                        ));
                    }
                    _ => panic!("carrier must remain held throughout the sweep"),
                }
            }
        }
        assert_eq!(note_ons, 1);
        assert_eq!(pitches.first(), Some(&(0, 36.)));
        assert_eq!(pitches.last(), Some(&(48000, 96.)));
        assert_eq!(pitches.len(), 501);
        for pair in pitches.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, 96);
            assert!((pair[1].1 - pair[0].1 - 0.12).abs() < 1e-10);
        }
        assert_eq!(audio.started.load(Acquire), 2);
        assert_eq!(audio.finished.load(Acquire), 2);
        playing.drive.gate = false;
        playing.drive.serial = 4;
        buffer.clear();
        playing.trial(
            &audio,
            48000,
            1024,
            &mut OutputEvents::from_buffer(&mut buffer),
        );
        assert_eq!(buffer.len(), 1);
        assert!(matches!(
            buffer.iter().next().unwrap().as_core_event(),
            Some(CoreEventSpace::NoteOff(_))
        ));
        assert_eq!(audio.finished.load(Acquire), 4);
    }
}

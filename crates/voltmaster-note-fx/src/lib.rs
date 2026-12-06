use clack_extensions::{gui::PluginGui, note_ports::PluginNotePorts, state::PluginState};
use clack_plugin::{
    events::{event_types::*, spaces::CoreEventSpace},
    prelude::*,
};
use std::sync::atomic::Ordering::Release;
use voltmaster_link::{BenchMain, Endpoint, Model, Role, Shared, location::ProjectLocation};

struct NoteFx;
impl Plugin for NoteFx {
    type Shared<'a> = Shared;
    type MainThread<'a> = BenchMain<'a, false>;
    type AudioProcessor<'a> = Processor<'a>;
    fn declare_extensions(b: &mut PluginExtensions<Self>, _: Option<&Shared>) {
        b.register::<PluginNotePorts>()
            .register::<PluginGui>()
            .register::<PluginState>()
            .register::<ProjectLocation>();
    }
}
impl DefaultPluginFactory for NoteFx {
    fn get_descriptor() -> PluginDescriptor {
        PluginDescriptor::new("org.voltmaster.note-fx", "Voltmaster")
            .with_vendor("wintoid")
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_features([clack_plugin::plugin::features::NOTE_EFFECT])
    }
    fn new_shared(host: HostSharedHandle<'_>) -> Result<Shared, PluginError> {
        Ok(Shared::for_host(Role::Main, host)?)
    }
    fn new_main_thread<'a>(
        host: HostMainThreadHandle<'a>,
        s: &'a Shared,
    ) -> Result<BenchMain<'a, false>, PluginError> {
        Ok(BenchMain::new(Model(s.endpoint.clone(), host)))
    }
}
struct Processor<'a> {
    endpoint: &'a Endpoint,
    clock: u64,
    second: u64,
    active: Option<Pckn>,
    bend_at: Option<u64>,
    epoch: u64,
    release_pending: bool,
    playing: events::Playing,
}
impl Processor<'_> {
    fn release(&mut self, time: u32, out: &mut OutputEvents) -> bool {
        self.bend_at = None;
        if let Some(id) = self.active {
            self.release_pending = true;
            if out.try_push(NoteOffEvent::new(time, id, 0.)).is_err() {
                return false;
            }
            self.active = None;
        }
        self.release_pending = false;
        true
    }
    fn bend_before(&mut self, end: u64, out: &mut OutputEvents) {
        if let (Some(at), Some(id)) = (self.bend_at, self.active)
            && at < end
            && out
                .try_push(NoteExpressionEvent::new(
                    at.saturating_sub(self.clock) as u32,
                    id,
                    NoteExpressionType::Tuning,
                    0.5,
                ))
                .is_ok()
        {
            self.bend_at = None;
            self.endpoint.bent();
        }
    }
}
impl<'a> PluginAudioProcessor<'a, Shared, BenchMain<'a, false>> for Processor<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        _: &BenchMain<'a, false>,
        s: &'a Shared,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        s.endpoint
            .music()
            .audio
            .rate
            .store(config.sample_rate.round() as u32, Release);
        Ok(Self {
            endpoint: &s.endpoint,
            clock: 0,
            second: config.sample_rate.round() as u64,
            active: None,
            bend_at: None,
            epoch: s.endpoint.capture_epoch(),
            release_pending: false,
            playing: events::Playing::default(),
        })
    }
    fn process(
        &mut self,
        _: Process,
        audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count();
        let mode = self.endpoint.mode();
        if mode == 3 {
            if self.active.is_some() && !self.release(0, events.output) {
                return Ok(ProcessStatus::Continue);
            }
            self.playing.process(
                &self.endpoint.music().audio,
                self.second as u32,
                frames,
                events,
            );
            self.endpoint.frames(frames);
            return Ok(ProcessStatus::Continue);
        }
        let epoch = self.endpoint.capture_epoch();
        if epoch != self.epoch {
            self.epoch = epoch;
            self.release_pending = self.active.is_some();
            self.bend_at = None;
        }
        if self.release_pending && !self.release(0, events.output) {
            self.clock += u64::from(frames);
            self.endpoint.frames(frames);
            return Ok(ProcessStatus::Continue);
        }
        for raw in events.input.iter() {
            let t = raw.header().time();
            if t >= frames || mode == 0 {
                continue;
            }
            self.bend_before(self.clock + t as u64, events.output);
            match raw.as_core_event() {
                Some(CoreEventSpace::NoteOn(n)) => {
                    if !self.release(t, events.output) {
                        break;
                    }
                    if events.output.try_push(raw).is_err() {
                        continue;
                    }
                    self.endpoint.note();
                    self.active = Some(n.pckn());
                    self.bend_at = (mode == 1).then_some(self.clock + t as u64 + self.second);
                    if mode == 2 && n.pckn().raw_key() == 64 {
                        let fine = 5.0 + 12.0 * (330.0_f64 / 440.0).log2();
                        let _ = events.output.try_push(NoteExpressionEvent::new(
                            t,
                            n.pckn(),
                            NoteExpressionType::Tuning,
                            fine,
                        ));
                    }
                }
                Some(CoreEventSpace::NoteOff(n))
                    if self.active.is_some_and(|a| a.matches(&n.pckn())) =>
                {
                    self.bend_at = None;
                    if events.output.try_push(raw).is_err() {
                        self.release_pending = true;
                        break;
                    }
                    self.active = None;
                }
                Some(CoreEventSpace::NoteChoke(n))
                    if self.active.is_some_and(|a| a.matches(&n.pckn())) =>
                {
                    self.bend_at = None;
                    if events.output.try_push(raw).is_err() {
                        self.release_pending = true;
                        break;
                    }
                    self.active = None;
                }
                Some(CoreEventSpace::NoteExpression(e))
                    if self.active.is_some_and(|a| a.matches(&e.pckn())) =>
                {
                    if e.expression_type() == Some(NoteExpressionType::Tuning) {
                        self.endpoint.tuning();
                    } else {
                        let _ = events.output.try_push(raw);
                    }
                }
                _ => {}
            }
        }
        self.bend_before(self.clock + frames as u64, events.output);
        self.clock += frames as u64;
        self.endpoint.frames(frames);
        Ok(ProcessStatus::Continue)
    }
    fn reset(&mut self) {
        self.playing.reset();
        self.endpoint
            .music()
            .audio
            .interruption
            .fetch_add(1, Release);
        self.bend_at = None;
        self.release_pending = self.active.is_some();
    }
    fn deactivate(self, _: &BenchMain<'a, false>) {
        self.endpoint
            .music()
            .audio
            .interruption
            .fetch_add(1, Release);
        self.endpoint.music().audio.rate.store(0, Release);
    }
    fn stop_processing(&mut self) {
        self.reset();
    }
}
clack_export_entry!(SinglePluginEntry<NoteFx>);
mod events;

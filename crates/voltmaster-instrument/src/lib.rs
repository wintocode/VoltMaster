//! VoltMaster CLAP instrument.
mod editor;
mod state;
mod transport;
mod worker;
use clack_extensions::{audio_ports::*, note_ports::*};
use clack_plugin::{
    events::{event_types::NoteExpressionType, spaces::CoreEventSpace},
    prelude::*,
    process::ConstantMask,
};
use editor::InstrumentModel;
use std::sync::{
    Arc,
    atomic::Ordering::{Acquire, Relaxed, Release},
};
use transport::{CHUNK, Mode};
use voltmaster_clap_ui::EditorMain;
use voltmaster_core::performance::{Address, NoteEvent, Performance};
use worker::Worker;
pub use worker::{Controller, Row, Settings, Snapshot};

pub struct Instrument;
pub struct Shared {
    pub controller: Arc<Controller>,
}
impl PluginShared<'_> for Shared {}
type MainThread<'a> = EditorMain<InstrumentModel<'a>>;
impl Drop for Shared {
    fn drop(&mut self) {
        self.controller.disconnect_host();
    }
}
impl Plugin for Instrument {
    type Shared<'a> = Shared;
    type MainThread<'a> = MainThread<'a>;
    type AudioProcessor<'a> = Processor<'a>;
    fn declare_extensions(builder: &mut PluginExtensions<Self>, _: Option<&Shared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>()
            .register::<clack_extensions::state::PluginState>()
            .register::<clack_extensions::gui::PluginGui>();
    }
}
impl DefaultPluginFactory for Instrument {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{INSTRUMENT, MONO};
        PluginDescriptor::new("org.voltmaster.instrument", "VoltMaster")
            .with_vendor("VoltMaster")
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_features([INSTRUMENT, MONO])
    }
    fn new_shared(host: HostSharedHandle<'_>) -> Result<Shared, PluginError> {
        let controller = Arc::new(Controller::default());
        controller.connect_host(host);
        Ok(Shared { controller })
    }
    fn new_main_thread<'a>(
        host: HostMainThreadHandle<'a>,
        shared: &'a Shared,
    ) -> Result<MainThread<'a>, PluginError> {
        Ok(EditorMain::new(InstrumentModel {
            control: shared.controller.clone(),
            host,
        }))
    }
}
impl clack_extensions::state::PluginStateImpl for InstrumentModel<'_> {
    fn save(&self, out: &mut clack_plugin::stream::OutputStream) -> Result<(), PluginError> {
        Ok(self.control.save_to(out)?)
    }
    fn load(&self, input: &mut clack_plugin::stream::InputStream) -> Result<(), PluginError> {
        Ok(self.control.load_from(input)?)
    }
}
fn event(raw: &UnknownEvent) -> Option<(usize, NoteEvent)> {
    let addr = |p: Pckn| Address {
        channel: p.raw_channel(),
        key: p.raw_key(),
        id: p.raw_note_id(),
    };
    let valid = |p: Pckn| matches!(p.raw_port_index(), -1 | 0);
    let e = match raw.as_core_event()? {
        CoreEventSpace::NoteOn(e) if e.pckn().raw_port_index() == 0 => {
            NoteEvent::On(addr(e.pckn()))
        }
        CoreEventSpace::NoteOff(e) if valid(e.pckn()) => NoteEvent::Off(addr(e.pckn())),
        CoreEventSpace::NoteChoke(e) if valid(e.pckn()) => NoteEvent::Off(addr(e.pckn())),
        CoreEventSpace::NoteExpression(e)
            if valid(e.pckn()) && e.expression_type() == Some(NoteExpressionType::Tuning) =>
        {
            NoteEvent::Tune(addr(e.pckn()), e.value())
        }
        CoreEventSpace::Midi(e) if e.port_index() == 0 => {
            let [status, key, value] = e.data();
            if key > 127 || value > 127 {
                return None;
            }
            let channel = status & 15;
            match status >> 4 {
                9 if value > 0 => NoteEvent::MidiOn(channel, key),
                8 | 9 => NoteEvent::MidiOff(channel, key),
                14 => NoteEvent::Bend(channel, u16::from(key) | (u16::from(value) << 7)),
                11 if matches!(key, 120 | 123) => NoteEvent::Off(Address {
                    channel: channel.into(),
                    key: -1,
                    id: -1,
                }),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((raw.header().time() as usize, e))
}
pub struct Processor<'a> {
    control: &'a Controller,
    worker: Worker,
    mode: Mode,
    version: u64,
    command: u64,
    transition_frames: u32,
    clock: u64,
    last_host_end: Option<u64>,
    performance: Performance,
}
impl Processor<'_> {
    fn clear(&mut self) {
        self.control.interrupt_from_audio();
        self.performance.reset();
        self.mode = Mode::Idle;
        self.version = u64::MAX;
        self.last_host_end = None;
        self.control.output.store(0, Relaxed);
        self.control.peak.store(0, Relaxed);
        self.control.key.store(0, Relaxed);
    }
}
impl<'a> PluginAudioProcessor<'a, Shared, MainThread<'a>> for Processor<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        _: &MainThread<'a>,
        shared: &'a Shared,
        cfg: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        let rate = cfg.sample_rate;
        if !rate.is_finite() || rate <= 0. {
            return Err(PluginError::Message("invalid sample rate"));
        }
        let worker = Worker::spawn(shared.controller.clone(), rate as u32)?;
        shared.controller.rate.store(rate as u32, Release);
        Ok(Self {
            control: &shared.controller,
            worker,
            mode: Mode::Idle,
            version: u64::MAX,
            command: 0,
            transition_frames: 0,
            clock: 0,
            last_host_end: None,
            performance: Performance::default(),
        })
    }
    fn process(
        &mut self,
        process: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        let n = audio.frames_count() as usize;
        if n == 0 {
            return Ok(ProcessStatus::Continue);
        }
        let start = process.steady_time.unwrap_or(self.clock);
        if process.steady_time.is_some() && self.last_host_end.is_some_and(|end| end != start) {
            self.clear();
        }
        self.clock = start.saturating_add(n as u64);
        self.last_host_end = process.steady_time.map(|_| self.clock);
        let version = self.control.audio.version();
        if self.version != version {
            self.performance.reset();
            self.command = start;
            self.transition_frames = n as u32;
            if let Some(mode) = self.control.audio.read(version) {
                self.mode = mode;
                self.version = version;
            } else {
                self.mode = Mode::Idle;
                self.version = u64::MAX;
            }
        }
        let trial = match self.mode {
            Mode::Trial { token, output } if self.control.live.load(Acquire) == token => {
                Some(output)
            }
            _ => None,
        };
        // Confirm the writable destination before acknowledging a change on its sample clock.
        if !audio.output_port(0).is_some_and(|mut p| {
            p.channels()
                .ok()
                .and_then(|c| c.into_f32())
                .is_some_and(|c| c.channel_count() >= 1)
        }) {
            self.clear();
            return Err(PluginError::Message("a mono f32 pitch output is required"));
        }
        let input = audio.input_port(0);
        let constant = input
            .as_ref()
            .is_some_and(|p| p.constant_mask().is_channel_constant(0));
        let channels = input.as_ref().and_then(|p| p.channels().ok()?.into_f32());
        let signal = channels.as_ref().and_then(|c| c.channel(0)).unwrap_or(&[]);
        let signal = if constant {
            &signal[..signal.len().min(1)]
        } else {
            signal
        };
        self.control
            .peak
            .store(voltmaster_clap_ui::return_peak(signal).to_bits(), Relaxed);
        // Input in the command's first duplex callback was captured before its CV was output.
        if trial.is_some() && start != self.command {
            for i in (0..n).step_by(CHUNK) {
                self.worker.queue.push(
                    self.version,
                    self.command,
                    self.transition_frames,
                    start + i as u64,
                    (n - i).min(CHUNK),
                    |j| {
                        let value = signal
                            .get(if constant { 0 } else { i + j })
                            .copied()
                            .unwrap_or(0.);
                        if value.is_subnormal() { 0. } else { value }
                    },
                );
            }
        }
        let mut port = audio
            .output_port(0)
            .ok_or(PluginError::Message("missing pitch output"))?;
        port.set_constant_mask(ConstantMask::FULLY_DYNAMIC);
        let mut channels = port
            .channels()?
            .into_f32()
            .ok_or(PluginError::Message("pitch output requires f32"))?;
        // The declared port is mono. Clear spare buffers from hosts that provide a wider layout.
        for index in 1..channels.channel_count() {
            if let Some(extra) = channels.channel_mut(index) {
                extra.fill(0.);
            }
        }
        let out = channels
            .channel_mut(0)
            .ok_or(PluginError::Message("missing pitch channel"))?;
        let table = if let Mode::Play(table) = &self.mode {
            Some(table)
        } else {
            None
        };
        self.performance.render_with_ends(
            table,
            out,
            events.input.iter().filter_map(event),
            |offset, n| {
                let end = clack_plugin::events::event_types::NoteEndEvent::new(
                    offset as u32,
                    Pckn::from_raw(0, n.channel, n.key, n.id),
                );
                events.output.try_push(end).is_ok()
            },
        );
        if let Some(cv) = trial {
            out.fill(cv);
        }
        self.control
            .output
            .store(out.last().copied().unwrap_or(0.).to_bits(), Relaxed);
        self.control.key.store(
            self.performance
                .current_key()
                .map_or(0, |k| i32::from(k) + 1),
            Relaxed,
        );
        Ok(ProcessStatus::Continue)
    }
    fn reset(&mut self) {
        self.clear();
    }
    fn stop_processing(&mut self) {
        self.clear();
    }
    fn deactivate(mut self, _: &MainThread<'a>) {
        self.clear();
        self.control.rate.store(0, Release);
        let mut m = self.control.lock();
        self.control.settle_interruption(&mut m);
    }
}
clack_export_entry!(SinglePluginEntry<Instrument>);

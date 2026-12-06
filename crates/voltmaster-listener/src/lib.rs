use clack_extensions::{
    audio_ports::PluginAudioPorts, audio_ports_config::PluginAudioPortsConfig, gui::PluginGui,
    note_ports::PluginNotePorts, state::PluginState,
};
use clack_plugin::{
    events::{event_types::NoteExpressionType, spaces::CoreEventSpace},
    prelude::*,
    process::audio::ChannelPair,
};
use voltmaster_link::{BenchMain, Endpoint, Model, Role, Shared, location::ProjectLocation};

struct Listener;
impl Plugin for Listener {
    type Shared<'a> = Shared;
    type MainThread<'a> = BenchMain<'a, true>;
    type AudioProcessor<'a> = Processor<'a>;
    fn declare_extensions(b: &mut PluginExtensions<Self>, _: Option<&Shared>) {
        b.register::<PluginAudioPorts>()
            .register::<PluginAudioPortsConfig>()
            .register::<PluginNotePorts>()
            .register::<PluginState>()
            .register::<PluginGui>()
            .register::<ProjectLocation>();
    }
}
impl DefaultPluginFactory for Listener {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::*;
        PluginDescriptor::new("org.voltmaster.listener", "Voltmaster Listener")
            .with_vendor("wintoid")
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_features([AUDIO_EFFECT, ANALYZER, MONO, STEREO])
    }
    fn new_shared(host: HostSharedHandle<'_>) -> Result<Shared, PluginError> {
        Ok(Shared::for_host(Role::Listener, host)?)
    }
    fn new_main_thread<'a>(
        host: HostMainThreadHandle<'a>,
        s: &'a Shared,
    ) -> Result<BenchMain<'a, true>, PluginError> {
        Ok(BenchMain::new(Model(s.endpoint.clone(), host)))
    }
}
struct Processor<'a> {
    endpoint: &'a Endpoint,
    clock: u64,
    rate: u32,
}
impl<'a> PluginAudioProcessor<'a, Shared, BenchMain<'a, true>> for Processor<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        _: &BenchMain<'a, true>,
        s: &'a Shared,
        config: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        s.endpoint.activate();
        Ok(Self {
            endpoint: &s.endpoint,
            clock: 0,
            rate: config.sample_rate.round() as u32,
        })
    }
    fn process(
        &mut self,
        _: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        let frames = audio.frames_count();
        let mut peak = 0f32;
        let epoch = self.endpoint.capture_epoch();
        for raw in events.input.iter() {
            match raw.as_core_event() {
                Some(CoreEventSpace::NoteOn(_)) => self.endpoint.note(),
                Some(CoreEventSpace::NoteExpression(e))
                    if e.expression_type() == Some(NoteExpressionType::Tuning) =>
                {
                    self.endpoint.tuning()
                }
                _ => {}
            }
        }
        if let Some(mut p) = audio.port_pair(0) {
            let (mask, _) = p.constant_masks();
            if let Some(mut out) = p.output() {
                out.set_constant_mask(mask);
            }
            let mut channels = p
                .channels()?
                .into_f32()
                .ok_or(PluginError::Message("Listener requires f32"))?;
            let listen = self.endpoint.mode() != 0;
            for (index, pair) in channels.iter_mut().enumerate() {
                let constant = mask.is_channel_constant(index as u64);
                let src = match pair {
                    ChannelPair::InputOutput(input, output) => {
                        if constant && !input.is_empty() {
                            output.fill(input[0])
                        } else {
                            output.copy_from_slice(input)
                        }
                        input
                    }
                    ChannelPair::InPlace(s) => s,
                    ChannelPair::InputOnly(s) => s,
                    ChannelPair::OutputOnly(s) => {
                        s.fill(0.);
                        continue;
                    }
                };
                if listen {
                    let measured = if constant && !src.is_empty() {
                        &src[..1]
                    } else {
                        src
                    };
                    peak = peak.max(voltmaster_link::return_peak(measured));
                    self.endpoint
                        .capture(index, epoch, self.rate, self.clock, src, constant);
                }
            }
        }
        self.clock += frames as u64;
        self.endpoint.set_peak(peak);
        self.endpoint.frames(frames);
        Ok(ProcessStatus::Continue)
    }
    fn reset(&mut self) {
        self.clock = 0;
        self.endpoint.activate();
        self.endpoint.set_peak(0.);
    }
    fn stop_processing(&mut self) {
        self.reset();
    }
}
clack_export_entry!(SinglePluginEntry<Listener>);

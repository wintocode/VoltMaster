mod editor;
mod probe;
use editor::{MainThread, ProbeSnapshot, ProbeTelemetry};
use std::sync::Arc;

use clack_extensions::{audio_ports::*, note_ports::*};
use clack_plugin::{events::spaces::CoreEventSpace, prelude::*, process::ConstantMask};
use probe::Probe;

struct RoutingPlugin;
struct Shared(Arc<ProbeTelemetry>);
impl PluginShared<'_> for Shared {}

impl Plugin for RoutingPlugin {
    type AudioProcessor<'a> = Processor<'a>;
    type Shared<'a> = Shared;
    type MainThread<'a> = MainThread;

    fn declare_extensions(builder: &mut PluginExtensions<Self>, _: Option<&Shared>) {
        builder
            .register::<PluginAudioPorts>()
            .register::<PluginNotePorts>()
            .register::<clack_extensions::gui::PluginGui>();
    }
}

impl DefaultPluginFactory for RoutingPlugin {
    fn get_descriptor() -> PluginDescriptor {
        use clack_plugin::plugin::features::{INSTRUMENT, MONO};
        PluginDescriptor::new("org.voltmaster.routing-probe", "VoltMaster Routing Probe")
            .with_vendor("VoltMaster")
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_features([INSTRUMENT, MONO])
    }

    fn new_shared(_: HostSharedHandle<'_>) -> Result<Shared, PluginError> {
        Ok(Shared(Arc::default()))
    }

    fn new_main_thread<'a>(
        _: HostMainThreadHandle<'a>,
        shared: &'a Shared,
    ) -> Result<MainThread, PluginError> {
        Ok(MainThread::new(editor::ProbeModel(shared.0.clone())))
    }
}

fn note_on(event: &UnknownEvent) -> Option<(usize, u8)> {
    let key = match event.as_core_event()? {
        CoreEventSpace::NoteOn(note) if note.pckn().raw_port_index() == 0 => {
            u8::try_from(note.pckn().raw_key()).ok()?
        }
        CoreEventSpace::Midi(midi) if midi.port_index() == 0 => {
            let [status, key, velocity] = midi.data();
            if status >> 4 != 9 || velocity == 0 {
                return None;
            }
            key
        }
        _ => return None,
    };
    (key < 128).then_some((event.header().time() as usize, key))
}

struct Processor<'a> {
    probe: Probe,
    blocks: u64,
    telemetry: &'a ProbeTelemetry,
}
impl<'a> Processor<'a> {
    fn new(telemetry: &'a ProbeTelemetry) -> Self {
        telemetry.publish(ProbeSnapshot::default());
        Self {
            probe: Probe::default(),
            blocks: 0,
            telemetry,
        }
    }
    fn render(&mut self, out: &mut [f32], events: impl Iterator<Item = (usize, u8)>, peak: f32) {
        self.probe.render(out, events);
        self.blocks = self.blocks.saturating_add(1);
        self.telemetry.publish(ProbeSnapshot {
            notes: self.probe.note_count(),
            blocks: self.blocks,
            cv: self.probe.level(),
            peak,
        });
    }
}

fn return_peak(audio: &Audio) -> f32 {
    let Some(port) = audio.input_port(0) else {
        return 0.0;
    };
    let Some(channels) = port
        .channels()
        .ok()
        .and_then(|channels| channels.into_f32())
    else {
        return 0.0;
    };
    let Some(input) = channels.channel(0) else {
        return 0.0;
    };
    let samples = if port.constant_mask().is_channel_constant(0) {
        &input[..input.len().min(1)]
    } else {
        input
    };
    voltmaster_clap_ui::return_peak(samples)
}

impl<'a> PluginAudioProcessor<'a, Shared, MainThread> for Processor<'a> {
    fn activate(
        _: HostAudioProcessorHandle<'a>,
        _: &MainThread,
        shared: &'a Shared,
        _: PluginAudioConfiguration,
    ) -> Result<Self, PluginError> {
        Ok(Self::new(&shared.0))
    }

    fn process(
        &mut self,
        _: Process,
        mut audio: Audio,
        events: Events,
    ) -> Result<ProcessStatus, PluginError> {
        let peak = return_peak(&audio);
        let mut port = audio
            .output_port(0)
            .ok_or(PluginError::Message("missing pitch output"))?;
        port.set_constant_mask(ConstantMask::FULLY_DYNAMIC);
        let mut channels = port
            .channels()?
            .into_f32()
            .ok_or(PluginError::Message("pitch output requires f32"))?;
        let output = channels
            .channel_mut(0)
            .ok_or(PluginError::Message("missing mono channel"))?;
        self.render(output, events.input.iter().filter_map(note_on), peak);
        Ok(ProcessStatus::Continue)
    }

    fn reset(&mut self) {
        self.probe.reset();
        self.blocks = 0;
        self.telemetry.publish(ProbeSnapshot::default());
    }
}

clack_export_entry!(SinglePluginEntry<RoutingPlugin>);

#[cfg(test)]
mod tests {
    use super::*;
    use clack_host::prelude::{AudioPortBuffer, AudioPortBufferType, AudioPorts, InputChannel};
    use clack_plugin::events::event_types::MidiEvent;

    fn process_block(
        dsp: &mut Processor,
        input: Option<InputChannel<f32>>,
        notes: &[MidiEvent],
    ) -> [f32; 8] {
        let mut samples = [f32::NAN; 8];
        let mut ins = AudioPorts::with_capacity(1, 1);
        let mut outs = AudioPorts::with_capacity(1, 1);
        let input_buffers = ins.with_input_buffers(input.map(|ch| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only([ch].into_iter()),
        }));
        let output_buffers = outs.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only([samples.as_mut_slice()].into_iter()),
        }]);
        dsp.process(
            Process {
                transport: None,
                steady_time: None,
            },
            output_buffers.to_plugin_audio_with_inputs(&input_buffers),
            Events {
                input: &InputEvents::from_buffer(&notes),
                output: &mut OutputEvents::void(),
            },
        )
        .unwrap();
        samples
    }

    #[test]
    fn telemetry_is_instance_local() {
        let a = ProbeTelemetry::default();
        let b = ProbeTelemetry::default();
        let mut a_dsp = Processor::new(&a);
        let mut signal = [0.1, f32::NAN, 0.3, -0.75, 0.4, 0., f32::INFINITY, -0.1];
        let q = 1. / 64.;
        let note = [MidiEvent::new(0, 0, [0x90, 72, 100])];
        assert_eq!(
            process_block(&mut a_dsp, Some(InputChannel::variable(&mut signal)), &note),
            [q; 8]
        );
        process_block(&mut a_dsp, Some(InputChannel::variable(&mut signal)), &[]);
        {
            let mut b_dsp = Processor::new(&b);
            assert_eq!(
                process_block(&mut b_dsp, Some(InputChannel::variable(&mut [0.; 8])), &[]),
                [0.; 8]
            );
        }
        assert_eq!(
            a.snapshot(),
            ProbeSnapshot {
                notes: 1,
                blocks: 2,
                cv: 1. / 64.,
                peak: 0.75
            }
        );
        assert_eq!(
            b.snapshot(),
            ProbeSnapshot {
                notes: 0,
                blocks: 1,
                cv: 0.,
                peak: 0.
            }
        );
        assert_eq!(process_block(&mut a_dsp, None, &[]), [q; 8]);
        assert_eq!(
            a.snapshot(),
            ProbeSnapshot {
                notes: 1,
                blocks: 3,
                cv: 1. / 64.,
                peak: 0.
            }
        );
        signal[0] = -0.125;
        assert_eq!(
            process_block(&mut a_dsp, Some(InputChannel::constant(&mut signal)), &[]),
            [q; 8]
        );
        assert_eq!(a.snapshot().peak, 0.125);
        process_block(
            &mut a_dsp,
            Some(InputChannel::variable(&mut [-f32::from_bits(127); 8])),
            &[],
        );
        assert_eq!(a.snapshot().peak, 0.0);
        process_block(&mut a_dsp, Some(InputChannel::variable(&mut [0.; 8])), &[]);
        assert_eq!(a.snapshot().peak, 0.0);
    }
}

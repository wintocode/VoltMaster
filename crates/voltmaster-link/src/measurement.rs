use voltmaster_core::{
    Acquisition, AcquisitionFailure, AcquisitionStatus, Hertz, Measurement, PitchIssue,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialKey {
    pub run: u128,
    pub sequence: u32,
}
#[derive(Default)]
pub(super) struct TrialOrder {
    last: Option<(TrialKey, u64)>,
}
impl TrialOrder {
    pub fn accept(&mut self, key: TrialKey, message_sequence: u64) -> bool {
        let fresh = self.last.is_none_or(|(previous, message)| {
            if previous.run == key.run {
                key.sequence > previous.sequence && message_sequence >= message
            } else {
                message_sequence > message
            }
        });
        if fresh {
            self.last = Some((key, message_sequence));
        }
        fresh
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Arm {
    pub key: TrialKey,
    pub tolerance: f64,
    pub identification: bool,
}
impl Arm {
    pub fn encode(self) -> String {
        format!(
            "{:032x},{},{},{}",
            self.key.run,
            self.key.sequence,
            self.tolerance,
            if self.identification {
                "identify"
            } else {
                "tune"
            }
        )
    }
    pub fn decode(value: &str) -> Option<Self> {
        let mut f = value.split(',');
        let run = u128::from_str_radix(f.next()?, 16).ok()?;
        let sequence = f.next()?.parse().ok()?;
        let tolerance: f64 = f.next()?.parse().ok()?;
        let identification = match f.next()? {
            "identify" => true,
            "tune" => false,
            _ => return None,
        };
        (run != 0 && sequence > 0 && tolerance.is_finite() && tolerance > 0. && f.next().is_none())
            .then_some(Self {
                key: TrialKey { run, sequence },
                tolerance,
                identification,
            })
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Reply {
    pub key: TrialKey,
    pub result: Result<Measurement, AcquisitionFailure>,
    pub rate: u32,
}
impl Reply {
    pub fn encode(self) -> String {
        let prefix = format!("{:032x},{},{}", self.key.run, self.key.sequence, self.rate);
        match self.result {
            Ok(m) | Err(AcquisitionFailure::Unstable(m)) => format!(
                "{prefix},{},{},{},{},{},{},{}",
                if self.result.is_ok() {
                    "ok"
                } else {
                    "unstable"
                },
                m.centre.get(),
                m.low.get(),
                m.high.get(),
                m.observations,
                m.first_frame,
                m.end_frame
            ),
            Err(AcquisitionFailure::Signal(p)) => format!("{prefix},{p:?}"),
            Err(_) => format!("{prefix},Timeout"),
        }
    }
    pub fn decode(value: &str) -> Option<Self> {
        let mut f = value.split(',');
        let key = TrialKey {
            run: u128::from_str_radix(f.next()?, 16).ok()?,
            sequence: f.next()?.parse().ok()?,
        };
        let rate = f.next()?.parse().ok()?;
        let tag = f.next()?;
        if !matches!(rate, 44_100 | 48_000 | 96_000) {
            return None;
        }
        let result = match tag {
            "ok" | "unstable" => {
                let mut hz = || Hertz::new(f.next()?.parse().ok()?).ok();
                let m = Measurement {
                    centre: hz()?,
                    low: hz()?,
                    high: hz()?,
                    observations: f.next()?.parse().ok()?,
                    first_frame: f.next()?.parse().ok()?,
                    end_frame: f.next()?.parse().ok()?,
                };
                if !(m.low <= m.centre
                    && m.centre <= m.high
                    && m.observations >= 2
                    && m.first_frame < m.end_frame)
                {
                    return None;
                }
                if tag == "ok" {
                    Ok(m)
                } else {
                    Err(AcquisitionFailure::Unstable(m))
                }
            }
            "Timeout" => Err(AcquisitionFailure::Timeout),
            t => Err(AcquisitionFailure::Signal(match t {
                "NoSignal" => PitchIssue::NoSignal,
                "Clipped" => PitchIssue::Clipped,
                "TooShort" => PitchIssue::TooShort,
                "Aperiodic" => PitchIssue::Aperiodic,
                "Ambiguous" => PitchIssue::Ambiguous,
                "UnsupportedSampleRate" => PitchIssue::UnsupportedSampleRate,
                "OutOfRange" => PitchIssue::OutOfRange,
                "NonFinite" => PitchIssue::NonFinite,
                _ => return None,
            })),
        };
        f.next().is_none().then_some(Self { key, result, rate })
    }
}
pub struct ListenerTrial {
    pub arm: Arm,
    pub epoch: u64,
    pub reply: Option<Reply>,
    rate: u32,
    channels: [Option<Acquisition>; 2],
    failures: [Option<AcquisitionFailure>; 2],
    next: [Option<u64>; 2],
}
impl ListenerTrial {
    pub fn new(arm: Arm, epoch: u64) -> Self {
        Self {
            arm,
            epoch,
            reply: None,
            rate: 0,
            channels: [None, None],
            failures: [None, None],
            next: [None, None],
        }
    }
    pub fn feed(&mut self, ch: usize, count: usize, rate: u32, first: u64, samples: &[f32]) {
        if self.reply.is_some() || ch >= count || self.failures[ch].is_some() {
            return;
        }
        if self.rate != 0 && self.rate != rate || self.next[ch].is_some_and(|f| f != first) {
            self.reply = Some(Reply {
                key: self.arm.key,
                result: Err(AcquisitionFailure::InvalidInterval),
                rate,
            });
            return;
        }
        self.rate = rate;
        self.next[ch] = Some(first + samples.len() as u64);
        if self.channels[ch].is_none() {
            let acquisition = if self.arm.identification {
                Acquisition::for_identification(rate)
            } else {
                Acquisition::new(rate)
            };
            let Ok(mut acq) = acquisition else {
                self.reply = Some(Reply {
                    key: self.arm.key,
                    result: Err(AcquisitionFailure::Signal(
                        PitchIssue::UnsupportedSampleRate,
                    )),
                    rate,
                });
                return;
            };
            if acq
                .begin(
                    first,
                    u64::from(rate) / 5,
                    first + u64::from(rate) * 12,
                    self.arm.tolerance,
                )
                .is_err()
            {
                return;
            }
            self.channels[ch] = Some(acq);
        }
        match self.channels[ch].as_mut().unwrap().push(first, samples) {
            AcquisitionStatus::Pending => {}
            AcquisitionStatus::Measured(m) => {
                self.reply = Some(Reply {
                    key: self.arm.key,
                    result: Ok(m),
                    rate,
                })
            }
            AcquisitionStatus::Failed(e) => {
                self.failures[ch] = Some(e);
                if self.failures[..count].iter().all(Option::is_some) {
                    let issue = self.failures[..count]
                        .iter()
                        .flatten()
                        .find(|e| matches!(e, AcquisitionFailure::Unstable(_)))
                        .copied()
                        .unwrap_or(e);
                    self.reply = Some(Reply {
                        key: self.arm.key,
                        result: Err(issue),
                        rate,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_runs_advance_without_rearming_released_or_stale_trials() {
        let mut order = TrialOrder::default();
        let first = TrialKey {
            run: 10,
            sequence: 1,
        };
        let next = TrialKey {
            run: 10,
            sequence: 2,
        };
        let second_run = TrialKey {
            run: 20,
            sequence: 1,
        };
        assert!(order.accept(first, 5));
        assert!(!order.accept(first, 6));
        assert!(order.accept(next, 6));
        assert!(!order.accept(second_run, 6));
        assert!(order.accept(second_run, 7));
        assert!(!order.accept(next, 6));
        assert!(!order.accept(second_run, 8));
    }
}

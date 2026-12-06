use crate::{Hertz, PitchDetector, PitchIssue, pitch::cents_between};
use std::collections::VecDeque;

const OBSERVATIONS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measurement {
    pub centre: Hertz,
    pub low: Hertz,
    pub high: Hertz,
    pub observations: usize,
    /// Inclusive start and exclusive end on the caller's sample clock.
    pub first_frame: u64,
    pub end_frame: u64,
}
impl Measurement {
    pub fn spread_cents(&self) -> f64 {
        cents_between(self.high.0, self.low.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AcquisitionFailure {
    InvalidInterval,
    Timeout,
    Signal(PitchIssue),
    Unstable(Measurement),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AcquisitionStatus {
    Pending,
    Measured(Measurement),
    Failed(AcquisitionFailure),
}

#[derive(Clone, Copy)]
struct Reading {
    start: u64,
    observation: crate::PitchObservation,
}

/// A bounded, worker-side acquisition for one pitch command. Each successful
/// reading uses fresh, nonoverlapping audio. Timestamps are absolute frames.
pub struct Acquisition {
    detector: PitchDetector,
    rate: u32,
    next_frame: u64,
    deadline: u64,
    tolerance: f64,
    required_observations: usize,
    window: usize,
    buffer: Vec<f32>,
    readings: VecDeque<Reading>,
    unstable: Option<Measurement>,
    last_issue: Option<PitchIssue>,
    state: AcquisitionStatus,
}

impl Acquisition {
    pub fn new(sample_rate_hz: u32) -> Result<Self, PitchIssue> {
        Ok(Self {
            detector: PitchDetector::new(sample_rate_hz)?,
            rate: sample_rate_hz,
            next_frame: 0,
            deadline: 0,
            tolerance: 0.,
            required_observations: OBSERVATIONS,
            window: 0,
            buffer: Vec::new(),
            readings: VecDeque::with_capacity(OBSERVATIONS),
            unstable: None,
            last_issue: None,
            state: AcquisitionStatus::Failed(AcquisitionFailure::InvalidInterval),
        })
    }

    /// Short confirmation for route-identification bends. Final tuning
    /// measurements must use `new`, which retains six independent windows.
    pub fn for_identification(sample_rate_hz: u32) -> Result<Self, PitchIssue> {
        let mut acquisition = Self::new(sample_rate_hz)?;
        acquisition.required_observations = 2;
        Ok(acquisition)
    }

    pub fn begin(
        &mut self,
        command_frame: u64,
        skip_frames: u64,
        deadline_frame: u64,
        tolerance_cents: f64,
    ) -> Result<(), AcquisitionFailure> {
        self.restart_evidence();
        self.state = AcquisitionStatus::Failed(AcquisitionFailure::InvalidInterval);
        let first = command_frame
            .checked_add(skip_frames)
            .ok_or(AcquisitionFailure::InvalidInterval)?;
        if first >= deadline_frame || !tolerance_cents.is_finite() || tolerance_cents <= 0. {
            return Err(AcquisitionFailure::InvalidInterval);
        }
        self.next_frame = first;
        self.deadline = deadline_frame;
        self.tolerance = tolerance_cents;
        self.state = AcquisitionStatus::Pending;
        Ok(())
    }

    fn restart_evidence(&mut self) {
        self.window = self.rate as usize / 10;
        self.buffer.clear();
        self.readings.clear();
        self.unstable = None;
        self.last_issue = None;
    }

    pub fn push(&mut self, first_frame: u64, mono: &[f32]) -> AcquisitionStatus {
        if self.state != AcquisitionStatus::Pending {
            return self.state;
        }
        let end = first_frame.saturating_add(mono.len() as u64);
        if !mono.is_empty() && first_frame < self.deadline {
            self.consume(first_frame, mono, end.min(self.deadline));
        }
        if self.state != AcquisitionStatus::Pending {
            return self.state;
        }
        if end >= self.deadline {
            let failure = if let Some(report) = self.unstable {
                AcquisitionFailure::Unstable(report)
            } else if let Some(issue) = self.last_issue {
                AcquisitionFailure::Signal(issue)
            } else {
                AcquisitionFailure::Timeout
            };
            self.state = AcquisitionStatus::Failed(failure);
        }
        self.state
    }

    fn consume(&mut self, first_frame: u64, mono: &[f32], limit: u64) {
        if first_frame > self.next_frame {
            self.restart_evidence();
            self.next_frame = first_frame;
        }
        while self.next_frame < limit && self.state == AcquisitionStatus::Pending {
            if self.unstable.is_some() {
                self.next_frame = limit;
                return;
            }
            let offset = (self.next_frame - first_frame) as usize;
            let base = self.rate as usize / 10;
            let mut count =
                (self.window - self.buffer.len()).min((limit - self.next_frame) as usize);
            if self.readings.is_empty() && self.window > base {
                count = count.min(base - self.buffer.len() % base);
            }
            self.buffer.extend_from_slice(&mono[offset..offset + count]);
            self.next_frame += count as u64;
            if self.buffer.len() == self.window {
                self.finish_window();
            }
            // A long window may still contain the initial attack. Once a
            // fresh short interval can stand on its own, restart from it.
            if self.readings.is_empty()
                && self.window > base
                && self.buffer.len() >= 2 * base
                && self.buffer.len().is_multiple_of(base)
                && let Ok(value) = self
                    .detector
                    .observe(&self.buffer[self.buffer.len() - base..])
            {
                self.buffer.clear();
                self.window = base;
                self.record(self.next_frame - base as u64, value);
            }
        }
    }

    fn finish_window(&mut self) {
        let observation = self.detector.observe(&self.buffer);
        if let Err(issue) = observation
            && issue.may_need_longer_window()
            && self.readings.is_empty()
            && self.window < self.rate as usize * 4
        {
            self.window = (self.window * 2).min(self.rate as usize * 4);
            self.last_issue = Some(issue);
            return; // Keep the contiguous prefix for the enlarged measurement.
        }
        let start = self.next_frame - self.buffer.len() as u64;
        self.buffer.clear();
        match observation {
            Err(issue) => {
                // Confirmation must cover one continuous run of good audio.
                self.readings.clear();
                self.last_issue = Some(issue);
            }
            Ok(value) => self.record(start, value),
        }
    }

    fn record(&mut self, start: u64, value: crate::PitchObservation) {
        self.last_issue = None;
        if self.readings.len() == self.required_observations {
            self.readings.pop_front();
        }
        self.readings.push_back(Reading {
            start,
            observation: value,
        });
        if self.readings.len() == self.required_observations {
            self.check_stability();
        }
    }

    fn check_stability(&mut self) {
        let mut hz = [0.; OBSERVATIONS];
        let mut lows = hz;
        let mut highs = hz;
        for (i, reading) in self.readings.iter().enumerate() {
            hz[i] = reading.observation.frequency.0;
            lows[i] = reading.observation.low.0;
            highs[i] = reading.observation.high.0;
        }
        let count = self.required_observations;
        hz[..count].sort_by(f64::total_cmp);
        lows[..count].sort_by(f64::total_cmp);
        highs[..count].sort_by(f64::total_cmp);
        let mid = count / 2;
        let report = Measurement {
            centre: Hertz((hz[mid - 1] * hz[mid]).sqrt()),
            low: Hertz(lows[0]),
            high: Hertz(highs[count - 1]),
            observations: count,
            first_frame: self.readings[0].start,
            end_frame: self.next_frame,
        };
        if report.spread_cents() <= 2. * self.tolerance {
            self.state = AcquisitionStatus::Measured(report);
        } else if cents_between(highs[count - 2], lows[1]) > 2. * self.tolerance {
            // More than a lone outlier supports the excessive spread. Retain
            // that evidence even if a later group happens to average to centre.
            self.unstable = Some(report);
        }
    }
}

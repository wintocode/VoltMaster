use super::*;

pub(super) fn initial_commands(
    keys: &[u8],
    bounds: OutputBounds,
    scale: NominalScale,
    seed: Option<&CalibrationTable>,
) -> Option<Vec<f32>> {
    let lo = f64::from(keys[0]);
    let hi = f64::from(*keys.last()?);
    let lower = f64::from(bounds.low);
    let upper = f64::from(bounds.high);
    let span = ((hi - lo) / scale.slope).min(upper - lower);
    let start = ((lo - scale.at_zero) / scale.slope).clamp(lower, (upper - span).max(lower));
    let mut values: Vec<_> = keys
        .iter()
        .map(|&key| start + (f64::from(key) - lo) / (hi - lo) * span)
        .collect();
    if let Some(table) = seed.filter(|t| {
        keys.iter()
            .any(|key| (t.grid().low..=t.grid().high).contains(key))
    }) {
        let grid = table.grid();
        let low_out = f64::from(table.outputs()[0].0);
        let high_out = f64::from(table.outputs().last()?.0);
        for (&key, value) in keys.iter().zip(&mut values) {
            *value = if key < grid.low {
                let step = (1. / scale.slope)
                    .min(((low_out - lower) / (f64::from(grid.low) - lo)).max(0.));
                low_out - f64::from(grid.low - key) * step
            } else if key > grid.high {
                let step = (1. / scale.slope)
                    .min(((upper - high_out) / (hi - f64::from(grid.high))).max(0.));
                high_out + f64::from(key - grid.high) * step
            } else {
                f64::from(table.output_at(MusicalPitch(f64::from(key))).0)
            };
        }
    }
    ordered(&values, bounds)
}

/// Reserve one representable sample per remaining key, including on one-sided routes.
pub(super) fn ordered(values: &[f64], bounds: OutputBounds) -> Option<Vec<f32>> {
    let mut ceilings = vec![bounds.high; values.len()];
    let mut top = bounds.high;
    for ceiling in ceilings.iter_mut().rev() {
        *ceiling = top;
        top = top.next_down();
    }
    let mut floor = bounds.low;
    let mut outputs = Vec::with_capacity(values.len());
    for (&value, ceiling) in values.iter().zip(ceilings) {
        if !value.is_finite() || floor > ceiling {
            return None;
        }
        let out = (value as f32).clamp(floor, ceiling);
        outputs.push(out);
        floor = out.next_up();
    }
    Some(outputs)
}

pub(super) fn retry_commands(n: usize, bounds: OutputBounds, old: &[f32]) -> Option<Vec<f32>> {
    let lo = f64::from(bounds.low);
    let width = f64::from(bounds.high) - lo;
    for inset in [0., 0.125] {
        let raw: Vec<_> = (0..n)
            .map(|i| lo + width * (inset + (1. - 2. * inset) * i as f64 / (n - 1) as f64))
            .collect();
        let next = ordered(&raw, bounds)?;
        if next != old {
            return Some(next);
        }
    }
    None
}

#[derive(Clone, Copy)]
pub(super) struct Fit {
    slope: f64,
    intercept: f64,
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let mid = values.len() / 2;
    (values[mid] + values[(values.len() - 1) / 2]) * 0.5
}

impl Fit {
    /// Theil–Sen fit including signed pair slopes. A majority must resolve an increase.
    fn robust(points: &[(f64, f64, f64, f64)]) -> Option<Self> {
        let mut slopes = Vec::new();
        let mut rising = 0;
        for (i, &(x, y, _, high)) in points.iter().enumerate() {
            for &(next_x, next_y, low, _) in &points[i + 1..] {
                if next_x <= x {
                    continue;
                }
                slopes.push((next_y - y) / (next_x - x));
                if low - high > 1e-7 {
                    rising += 1;
                }
            }
        }
        if rising * 2 <= slopes.len() {
            return None;
        }
        let slope = median(&mut slopes);
        if !slope.is_finite() || slope <= 0. {
            return None;
        }
        let mut intercepts: Vec<_> = points.iter().map(|&(x, y, _, _)| y - slope * x).collect();
        Some(Self {
            slope,
            intercept: median(&mut intercepts),
        })
    }

    pub(super) fn from_sweep(sweep: &[PointResult]) -> Option<Self> {
        let points: Vec<_> = sweep
            .iter()
            .filter_map(|p| {
                p.evidence.ok().map(|m| {
                    (
                        f64::from(p.trial.output.0),
                        pitch(m.centre),
                        pitch(m.low),
                        pitch(m.high),
                    )
                })
            })
            .collect();
        Self::robust(&points)
    }

    fn inverse(self, pitch: f64) -> f64 {
        (pitch - self.intercept) / self.slope
    }
}

pub(super) fn global_candidates(
    sweep: &[PointResult],
    fit: Fit,
    mode: CalibrationMode,
) -> Vec<f64> {
    // An affine transform of a measured seed retains the spacing of its nonlinear table.
    let seed = if mode == CalibrationMode::Recalibrate {
        let points: Vec<_> = sweep
            .iter()
            .map(|p| {
                let y = f64::from(p.trial.key);
                (f64::from(p.trial.output.0), y, y, y)
            })
            .collect();
        Fit::robust(&points)
    } else {
        None
    };
    sweep
        .iter()
        .map(|p| {
            let expected = seed.map_or(f64::from(p.trial.key), |s| {
                s.slope * f64::from(p.trial.output.0) + s.intercept
            });
            fit.inverse(expected)
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Reading {
    x: f64,
    y: f64,
}

fn reading(point: &PointResult, tolerance: Cents) -> Option<Reading> {
    let m = point.evidence.ok()?;
    let centre = pitch(m.centre);
    let low = pitch(m.low);
    let high = pitch(m.high);
    // Centre the observed range when merely centring its median would leave an edge outside.
    let y = if (centre - low).max(high - centre) * 100. > tolerance.0 {
        (low + high) * 0.5
    } else {
        centre
    };
    Some(Reading {
        x: f64::from(point.trial.output.0),
        y,
    })
}

pub(super) fn local_candidates(
    sweep: &[PointResult],
    previous: Option<&[PointResult]>,
    fit: Fit,
    settings: CalibrationSettings,
) -> Result<Vec<f64>, CalibrationFailure> {
    let width = f64::from(settings.bounds.high) - f64::from(settings.bounds.low);
    sweep
        .iter()
        .enumerate()
        .map(|(i, point)| {
            let target = f64::from(point.trial.key);
            let Some(here) = reading(point, settings.tolerance) else {
                return Ok(fit.inverse(target));
            };
            // An incomplete pass must recenter every reachable point. Holding
            // an already-passing command can let a common tuning drift carry it
            // beyond tolerance while the remaining points are being corrected.
            if point.beyond_limit(settings) {
                return Ok(here.x);
            }
            if point.in_tolerance {
                return Ok(here.x + (target - here.y) / fit.slope);
            }
            let mut below: Option<Reading> = None;
            let mut above: Option<Reading> = None;
            let mut nearest: Option<(f64, f64)> = None;
            // Give fresh readings precedence. A single bad endpoint must expire
            // even when later commands approach it from the same direction.
            let previous_trial = previous
                .map(|pass| &pass[i])
                .filter(|old| old.trial.output != point.trial.output);
            for r in sweep
                .iter()
                .chain(previous_trial)
                .filter_map(|p| reading(p, settings.tolerance))
            {
                if r.y <= target && below.is_none_or(|b| r.x > b.x) {
                    below = Some(r);
                }
                if r.y >= target && above.is_none_or(|a| r.x < a.x) {
                    above = Some(r);
                }
                let distance = (r.x - here.x).abs();
                if distance > 0. {
                    let slope = (r.y - here.y) / (r.x - here.x);
                    if slope > 0. && nearest.is_none_or(|(d, _)| distance < d) {
                        nearest = Some((distance, slope));
                    }
                }
            }
            if let (Some(lo), Some(hi)) = (below, above)
                && lo.x < hi.x
            {
                if lo.y == target {
                    return Ok(lo.x);
                }
                if hi.y == target {
                    return Ok(hi.x);
                }
                let inner_low = (lo.x as f32).next_up();
                let inner_high = (hi.x as f32).next_down();
                if inner_low > inner_high {
                    return Err(CalibrationFailure::NoProgress);
                }
                let step = lo.x + (target - lo.y) / (hi.y - lo.y) * (hi.x - lo.x);
                if step.is_finite() && step > lo.x && step < hi.x {
                    return Ok(f64::from((step as f32).clamp(inner_low, inner_high)));
                }
                return Ok((lo.x + hi.x) * 0.5);
            }
            let slope = nearest.map_or(fit.slope, |(_, slope)| slope);
            let step = here.x + ((target - here.y) / slope).clamp(-width * 0.25, width * 0.25);
            if step as f32 == here.x as f32 {
                let adjacent = if target > here.y {
                    (here.x as f32).next_up()
                } else {
                    (here.x as f32).next_down()
                };
                return Ok(f64::from(adjacent));
            }
            Ok(step)
        })
        .collect()
}

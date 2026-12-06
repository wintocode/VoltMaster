#[derive(Default)]
pub(crate) struct Probe {
    level: f32,
    note_count: u64,
}

impl Probe {
    pub(crate) fn render(
        &mut self,
        output: &mut [f32],
        note_ons: impl Iterator<Item = (usize, u8)>,
    ) {
        let mut cursor = 0;
        for (offset, key) in note_ons {
            if offset >= output.len() || offset < cursor {
                continue;
            }
            output[cursor..offset].fill(self.level);
            cursor = offset;
            self.note_count = self.note_count.saturating_add(1);
            match key {
                60 => self.level = 0.0,
                72 => self.level = 1.0 / 64.0,
                _ => {}
            }
        }
        output[cursor..].fill(self.level);
    }

    pub(crate) fn level(&self) -> f32 {
        self.level
    }
    pub(crate) fn note_count(&self) -> u64 {
        self.note_count
    }
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::Probe;

    #[test]
    fn timed_steps_fill_and_hold() {
        let q = 1.0 / 64.0;
        let mut out = [f32::NAN; 8];
        Probe::default().render(&mut out, [(2, 72), (6, 60)].into_iter());
        assert_eq!(out, [0., 0., q, q, q, q, 0., 0.]);
    }

    #[test]
    fn last_frame_carries_into_next_block() {
        let mut probe = Probe::default();
        let mut out = [f32::NAN; 3];
        probe.render(&mut out, [(2, 72)].into_iter());
        assert_eq!(out, [0., 0., 1.0 / 64.0]);
        let mut next = [f32::NAN; 5];
        probe.render(&mut next, std::iter::empty());
        assert_eq!(next, [1.0 / 64.0; 5]);
        probe.render(&mut [], std::iter::empty());
        probe.render(&mut next, [(0, 60), (0, 72), (1, 85)].into_iter());
        assert_eq!(next, [1.0 / 64.0; 5]);
        assert_eq!(probe.note_count(), 4);
        probe.reset();
        assert_eq!((probe.level(), probe.note_count()), (0., 0));
    }
}

use voltmaster_core::calibration::{CalibrationGrid, CalibrationTable, OutputBounds};
use voltmaster_core::performance::{Address, NoteEvent, Performance};

fn table() -> CalibrationTable {
    CalibrationTable::from_outputs(
        CalibrationGrid::new(48, 72, 12).unwrap(),
        OutputBounds::new(-1., 1.).unwrap(),
        &[-0.375, 0., 0.375],
    )
    .unwrap()
}
fn note(key: i16, id: i32) -> Address {
    Address {
        channel: 0,
        key,
        id,
    }
}

#[test]
fn notes_resume_bend_clamp_and_hold_at_exact_sample_offsets() {
    let a = note(54, 1);
    let b = note(68, 2);
    let seq = [
        (1, NoteEvent::On(a)),
        (3, NoteEvent::On(b)),
        (4, NoteEvent::Tune(b, 16.)),
        (6, NoteEvent::Off(b)),
        (7, NoteEvent::Bend(0, 16383)),
        (9, NoteEvent::Off(a)),
        (10, NoteEvent::Bend(0, 0)),
    ];
    let expected = [
        0., -0.1875, -0.1875, 0.25, 0.375, 0.375, -0.1875, -0.125, -0.125, -0.125, -0.125, -0.125,
    ];
    for block in [1, 17, 128] {
        let table = table();
        let mut p = Performance::default();
        let mut out = [f32::NAN; 135];
        for (n, chunk) in out.chunks_mut(block).enumerate() {
            let start = n * block;
            let end = start + chunk.len();
            p.render(
                Some(&table),
                chunk,
                seq.iter()
                    .filter(|(i, _)| (start..end).contains(i))
                    .map(|(i, e)| (i - start, *e)),
            );
        }
        assert_eq!(out[..12], expected);
        assert!(out[12..].iter().all(|&x| x == -0.125));
    }
}

#[test]
fn releases_match_note_identity_and_uncalibrated_events_are_discarded() {
    let t = table();
    let mut p = Performance::default();
    let a = note(54, 11);
    let b = note(54, 13);
    let mut out = [9.; 6];
    p.render(None, &mut out, [(0, NoteEvent::On(a))]);
    assert_eq!(out, [0.; 6]);
    p.render(
        Some(&t),
        &mut out,
        [
            (1, NoteEvent::On(a)),
            (2, NoteEvent::On(b)),
            (2, NoteEvent::Tune(b, 1.)),
            (4, NoteEvent::Off(b)),
            (5, NoteEvent::Off(a)),
        ],
    );
    assert_eq!(out, [0., -0.1875, -0.15625, -0.15625, -0.1875, -0.1875]);
    p.reset();
    p.render(
        Some(&t),
        &mut out,
        [(2, NoteEvent::Tune(a, 9.)), (4, NoteEvent::Off(a))],
    );
    assert_eq!(out, [0.; 6]);
}

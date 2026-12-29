use rindra_core::{Curve, Pickup, Velocity};

#[test]
fn contact_preserves_the_recalled_level_in_both_directions() {
    let mut target = Pickup::new(-24.0, 0.0, -18.0, Some(106)).unwrap();
    for v in [105, 120, 33] {
        assert_eq!(target.update(v), -18.0);
        assert_eq!(target.waiting_for(), Some(32));
    }
    assert_eq!(target.update(32), -18.0);
    assert_eq!(target.waiting_for(), None);
    assert_eq!(format!("{:.1}", target.update(31)), "-18.2");

    let mut lower = Pickup::new(-24.0, 0.0, -18.0, None).unwrap();
    for v in [15, 31, 36] {
        assert_eq!(lower.update(v), -18.0);
    }
    assert_eq!(lower.waiting_for(), None);
    assert!(lower.update(37) > -18.0);
    assert_eq!(lower.update(127), 0.0);
    assert_eq!(lower.update(0), -24.0);
}

#[test]
fn linked_targets_have_independent_markers_and_may_be_reversed() {
    let mut piano = Pickup::new(-24.0, 0.0, -18.0, Some(106)).unwrap();
    let mut strings = Pickup::new(0.0, -24.0, -14.0, Some(106)).unwrap();
    assert_eq!(strings.waiting_for(), Some(74));
    assert_eq!(piano.update(71), -18.0);
    assert_eq!(strings.update(71), -14.0);
    assert_eq!(piano.update(30), -18.0);
    assert!(strings.update(30) > -14.0);
    assert!(piano.update(29) < -18.0);
    assert_eq!(strings.update(0), 0.0);
    assert!(Pickup::new(-12.0, 0.0, -18.0, None).is_none());
    assert!(Pickup::new(0.0, 0.0, 0.0, None).is_none());
}

#[test]
fn a_skipped_marker_at_the_end_keeps_the_contact_level_on_return() {
    for (end, step) in [(0, 1), (127, 126)] {
        let mut target = Pickup::new(-24.0, 0.0, -18.0, Some(127 - end)).unwrap();
        assert_eq!(target.update(end), -18.0);
        assert!((target.update(step) + 18.0).abs() < 0.2);
        assert_eq!(target.update(end), -18.0);
        // Visiting the opposite endpoint restores the full range.
        target.update(127 - end);
        assert_eq!(target.update(end), if end == 0 { -24.0 } else { 0.0 });
    }
}

#[test]
fn decimal_endpoints_can_be_recalled_in_either_direction() {
    for (from, to, end) in [(-60.0, -0.1, 127), (-0.1, -60.0, 0)] {
        let mut target = Pickup::new(from, to, -59.0, None).unwrap();
        let marker = target.waiting_for().unwrap();
        assert_eq!(target.update(marker), -59.0);
        let db = target.update(end);
        assert_eq!(db, -0.1);
        let mut recalled = Pickup::new(from, to, db, None).unwrap();
        assert_eq!(recalled.waiting_for(), Some(end));
        assert_eq!(recalled.update(end), db);
        assert_eq!(recalled.update(127 - end), -60.0);
    }
}

#[test]
fn velocity_tables_exclude_releases_and_respect_bounds() {
    assert!(Velocity::new(0, 127, None, Curve::Linear).is_none());
    assert!(Velocity::new(10, 127, Some(10), Curve::Hard).is_none());
    assert!(Velocity::new(1, 127, None, Curve::Fixed(0)).is_none());
    for curve in [Curve::Linear, Curve::Hard, Curve::Soft, Curve::Fixed(96)] {
        let table = Velocity::new(80, 127, Some(110), curve).unwrap();
        assert_eq!(table.map(0), None);
        assert_eq!(table.map(79), None);
        assert_eq!(table.map(128), None);
        let values: Vec<_> = (80..=127).map(|v| table.map(v).unwrap()).collect();
        assert!(values.is_sorted());
        if curve == Curve::Fixed(96) {
            assert!(values.iter().all(|v| *v == 96));
        } else {
            assert_eq!(values[0], 1);
            assert_eq!(values.last(), Some(&127));
        }
    }
}
